# Inventory: the renderer boundary and the frame loop

Scope: `web/src/render/types.ts` (the `Renderer` contract), `web/src/render/pc/PlayCanvasRenderer.ts` (4,717 lines, the
orchestrator), `pc/engine.ts`, `pc/device.ts`, `pc/layers.ts`, `pc/space.ts`, `pc/camera.ts`, `shared/pacing.ts`,
`shared/frameClock.ts`, `shared/resolution.ts`, `shared/cameraRig.ts`, and the callers (`game/host.ts`, `game/session.ts`,
`game/menuScene.ts`, `game/buildmode.ts`, `game/landMode.ts`, `game/walk.ts`, audio, voice, `ui/`). Paths below are
relative to `web/src/` unless they start with `render/`, which means `web/src/render/`. `PCR` = `render/pc/PlayCanvasRenderer.ts`.
The subsystems PCR drives (sun shadows, house, street, lamps, mirrors, post, characters…) are in other inventory files;
this file covers how they are driven, in what order, and how often.

---

## 1. Today's threading and ownership

- **Main thread does all rendering.** PCR is constructed in `game/host.ts:433` (`new PlayCanvasRenderer({assets, content, backend}, qualityFromSettings(...))`), `init(canvas)` on a DOM `<canvas class="scene">` (`host.ts:461`). One renderer outlives sessions (engine + compiled pipelines kept); recreated only when a restart-only setting changes (`host.ts:423`, `RESTART_KEYS`: graphics preset, renderer backend…), with a **fresh canvas** (a canvas that held WebGPU can't give WebGL2: `host.ts:142`).
- **Sim runs in a worker** (`core/sim.worker.ts`) and publishes snapshots into a `SharedArrayBuffer` ring (`core/snapshot.ts:241` `createSharedSnapshot`, 3 slots; postMessage fallback when not cross-origin-isolated: `core/bridge.ts:188`, `core/protocol.ts:1516`). Main thread `bridge.sync(now)` + `bridge.frame(now)` (`core/bridge.ts:466,504`) produce a `FrameState {prev, curr: Float32Array, alpha, steps, layout, now}` (`core/bridge.ts:48`) — interpolation one step behind the sim, extrapolating ≤15 ms (`MAX_EXTRAPOLATION_MS`). The renderer reads `curr`/`prev` by `layout` offsets (header: minute, day, speed, simCount, staffCount; per-sim stride: x, z, away, emotion…; `PCR:3117-3125, 3236, 4471`).
- **World structure** (`WorldStructure`, `core/protocol.ts`) arrives as a message (structured clone) and is handed to `setWorld` whole; the sim sends one for every door opened / growth stage (`structure_version`), so most are *patched*, not rebuilt (§10).
- **Render-data workers** exist already (`render/shared/renderData.worker.ts`, `OffThreadLand`): landscape shading/grass field are computed off-thread; the overview build overlaps with them (`PCR:3568-3575`).
- **A second engine** (`render/preview/*`: portraits, creator stage, catalog thumbnails/turntables, colour studio) runs on its own device and canvas (`createSideApp`, `pc/device.ts:108`). Its contract: `SimPreviews`, `SimStage`, `ItemPreviews`, `ItemStage` (`render/types.ts:813-925`). Must be replaced too (offscreen render + readback to image URL; `holdAhead` exists because a preview's pipeline build + readback held big-world frames 50–200 ms: `types.ts:870-875`).
- **Input is attached inside the renderer**: `OrbitControls.attach(canvas)` (`PCR:1081`, `render/shared/orbit.ts:277-342`) listens to pointerdown/move/up/cancel, lostpointercapture, wheel (passive), keydown/keyup, blur, contextmenu on the canvas and `window` blur. A render worker on an OffscreenCanvas cannot receive these: input must be forwarded (or the orbit controller kept on the main thread, posting the pose; see §20).
- **ResizeObserver** on the canvas (`PCR:882`), `window.resize`, `matchMedia` DPR watch (`render/shared/resolution.ts:35`) drive `applyResolution` (main-thread DOM APIs; forward to the worker).
- **`window` debug hooks** under `?debug`: `__renderer`, `__scene`, `__app` (`PCR:1083`), dev-only `__samplers`, `__streetBridges`, `__streetGap`, `__groundDrawn` (`PCR:896-916`), `installLandDebug` (`PCR:1085`). Bench/check tools (`tools/bench/*.mjs`, `debug/bench.ts`) call `RendererDebugHooks` (`types.ts:456-467`) through `window.__renderer` synchronously.
- **`townView` global** (`render/shared/townView.ts`): renderer writes `blend`, `radius`, `target`, `project` each frame (`PCR:1430-1435`, `PCR:757`); Svelte `ui/town/TownTags.svelte:137`, `ChosenPin.svelte:36` read `blend` and call `project()` synchronously per frame; `session.ts:1709` sets `goTo`.

---

## 2. The `Renderer` interface, method by method

Kind: **F** = called every frame; **E** = event/edge (on change); **S** = synchronous read-back the caller uses at once
(must stay sync or become a cached mirror on the main thread); **A** = async (Promise). Caller files in brackets.

### 2.1 Lifecycle and loop
| Method | Kind | What it does / notes |
|---|---|---|
| `init(canvas)` `types.ts:486` | A | Device, app, every subsystem, orbit attach, environment IBL load. [`host.ts:437`] (`PCR:877-1091`) |
| `run(onFrame, onView?)` `:698` | E | Stores the per-frame callbacks, `setActive(true)` (`PCR:1101`). `onFrame(now)` = session's loop (`session.ts:2198-2226`): `bridge.sync`, `bridge.frame`, **`renderer.update(frame)`**, **`renderer.setHeldObject(..)`**, build handles sync, voices/world sound/director. `onView()` after the camera has taken the frame's input, before drawing: bubbles, room overlay placed with `project` (`session.ts:2227-2231`). |
| `update(frame)` `:500` | F | The sim-driven per-frame work (§6). Must not allocate. |
| `setActive(on)` `:700` | E | Starts/stops the rAF loop via the pacer (`PCR:1107`). Host: active while a game is live, the menus' town shows, or a session is preparing (`host.ts:411-415`). |
| `hold(on)` `:706` | E | A full-screen menu covers the view: draw `HOLD_FRAMES`=2 more (frosted glass shows the last), then only frames someone awaits (`PCR:1116`, `1263-1266`). [`host.ts:398`] |
| `framesRendered(n)` `:711` | A | Resolves after n drawn frames, or `FRAME_WAIT_LIMIT_MS`=15 s (`PCR:1159`). Used everywhere as "wait until drawn" (warm-up, town shown, thumbnails, bench). Waiters force a draw even when held/covered (`PCR:1265, 1309`). |
| `framesOnDemand(on)` / `drawFrame(time)` / `restartClocks()` / `restartLife()` `:657-670` | E/S/A | Fixed-step playback for benches (§5). [`session.ts:2265-2307`] |
| `onFailure` `:718` | E | `'frames'` after 60 consecutive failed frames (`FAILED_FRAMES_LIMIT`, `PCR:1318-1321`), `'device'` on `devicelost` (`PCR:922`). Host shows crash screen (`host.ts:105`). |
| `clear()` `:737` | E | End of session; cached meshes + landscape kept (`PCR:2764`). |
| `dispose()` `:807` | E | Tears down every subsystem, detaches DOM listeners, destroys app (`PCR:4656-4716`). |

### 2.2 World content
| Method | Kind | Notes |
|---|---|---|
| `setWorld(world, view)` `:492` | A | Build/patch pipeline (§10). [`session.ts:1577,1578,1719`; warm-up re-enters it] |
| `setItems(items)` `:494` | E | Food/dishes (changes far more often than the world). [`session.ts:1412`] |
| `setLampsOff(set)` `:496` | E | Lamps' light, glow, fans/fires (`PCR:3455`). |
| `setCurtainsShut(set)` `:498` | E | Curtains' `night` clip held, window light kept in, garden pools dimmed (`PCR:3461`). |
| `setFlatsOpen(fn)` `:645` | E + polled | Predicate re-asked every `FLATS_ASK_MS`=250 ms inside `update` (`PCR:3125`). Closed flats get a lid, their things/residents not drawn. |
| `setStorey(k)` `:637` | E | Hides storeys above, moves `storeyLayer`, re-places room lights, triggers a `setWorld` re-run (`PCR:4578-4589`). |
| `setWallMode(mode)` `:596` | E | up / cutaway / down; cutaway is a vertex-shader drop driven by 4 look bits (`PCR:2921-2938`, updated every frame from camera alpha with change detection). |
| `holdModelRefresh(on)` `:716` | E | Gathers model-file-arrived rebuilds into one (`shared/modelRefresh.ts`). |
| `parseAhead(files)` / `prepareAsset(key, kind)` `:534,540` | E | Idle-time model parsing (needs ≥`PARSE_IDLE_MS`=8 ms idle via `requestIdleCallback`-like `idleMoment`, not while building/streaming/town; `PCR:1221-1242`); catalog hover pre-read after `PREPARE_AFTER_MS`=150 ms (`PCR:1244`). |
| `texturesReady()` / `streamSettled(ms)` / `whenSettled(ms)` / `building()` | A/S | Loading & bench gates (`PCR:1172-1197`). |
| `setCovered(on)` / `onLoadStep(fn)` | E | Loading screen covers view → world-build slices 40 ms (§10); progress callback (labels 'Laying out the land' 0.05 … 'Finding the birds' 0.6, warm-up 0.65–1). |
| `warmGame(frame)` `:505` | A | Pipeline warm-up (§14). [`session.ts:2250`] |

### 2.3 Camera
| Method | Kind | Notes |
|---|---|---|
| `focus(x,z)` / `flyTo(x,z)` / `glideTo(x,z,r?,follow?,done?)` | E | Move target; `Flight` (shared/focus.ts) glides, player pan/zoom cancels (`PCR:1529-1555, 1575-1598`). |
| `cameraPose()` / `setCameraPose(p)` | S/E | Debug reports, bench (`PCR:1513-1527`). |
| `setGameShot(shot, cut)` | E | Director takes the camera (`GameCameraRig`, §8). [`session.ts` ×5, `debug/bench.ts`] |
| `followSim(i)` | E | Keep resident centred; exp ease 0.5 s + `keepUp` ≤1.2 m gap (`PCR:1988-2000`). |
| `setWalkView(i)` / `setWalkLook(h,p)` | E (look: every mouse move) | First-person; body hidden (`characters.unseen`), orbit disabled (`PCR:1933-1959`). [`game/walk.ts`] |
| `setLeftDragCamera(on)` | E | Orbit buttons [0,1,2] vs [1,2] (`PCR:2002`). |
| `onFocusLot(fn)` | E | Roaming camera settled on a lot → game decides to `setWorld` it (`PCR:1608-1615`). |
| `onWatch(fn)` / `setDetailTight(on)` | E | Streamed-chunk rect reported to the sim's full-detail area (`PCR:1849-1880`); at super speed only ±1 chunk (`TIGHT_CHUNKS`). |

### 2.4 Synchronous read-backs (all CPU-side today; none reads the GPU)
| Method | Caller frequency | How |
|---|---|---|
| `pick(x,y)` → `{ground, objectId, itemId}` | every pointer move in build/buy/live (`session.ts:1881-1968`, `menuScene.ts:408`) | Analytic CPU ray vs storey floor plane, placed objects' boxes, item boxes (`render/pc/picking.ts`, no GPU picking). Keeps last ray for `pickPlane`/`pickOnWall`. |
| `pickPlane(h)`, `pickOnWall(axis,line,row)`, `objectBox(id)`, `handleAt(x,y)` | pointer drags [`buildmode.ts`] | Last ray vs plane / wall line; handles projected and hit-tested in screen space (`PCR:4138-4169`). |
| `buildingAt(x,y)` | click | Ray vs every plot's house prism (footprint, ground min −0.5 to max + wall height + `PICK_ROOF`=4 m), viewed lot's ground wins (`PCR:4109-4136`). Linear over plots. |
| `pickLand(x,y)` | land brush pointer moves, town zoom/drag | Ray march to land height field (`marchToGround`). |
| `project(x,y,z,out)` | per frame per bubble/tag/sound source (`game/bubbles.ts`, `audio/*.ts`, `voice/index.ts`, `roomOverlay.ts`, `landMode.ts`) | CPU view-proj multiply (`render/pc/camera.ts:173`). |
| `townView.project` | per frame per town tag (Svelte) | `GameCamera.projectWith` on a VP copied at `applyCamera` (`PCR:757, 1429`). |
| `simHead(i,out)` / `simSpot(i,out)` / `simStride(i,out)` | per frame (audio footsteps, bubbles, voice, director, session) | From the characters' last posed state / snapshot (`PCR:4471-4492, 4535`). |
| `heightAt(x,z)` | town tags, session | Landscape height field minus datum (`PCR:4483`). |
| `gust(x,z)` | audio (wind in leaves) | Analytic wind field (`pc/nature.ts windGust`). |
| `birds()` / `birdSings(id,s)` / `doorSounds()` | audio each look | Pooled arrays handed over; `doorSounds` double-buffers 16 (`PCR:4539-4552`). |
| `stats()` | F3 overlay, devlog every `SAMPLE_MS`, bench | §16. |
| `townShown`, `townDistance` | menus | getters. |
| `settleLand(rect, before)` | end of land stroke | Mutates the land in place, returns changed rect (sync). |
| `cameraInfo()`, `objectClips/objectMotions/objectPoints` | dev tools | `RendererDebugHooks`. |

### 2.5 Build/buy previews (all **E**, "cheap, call on every pointer move")
`setPlacementGhost`, `setHeldObject` (called **every frame** by session: `session.ts:2208`, must be no-op when unchanged), `setResizeHandles`, `setEdgePreview`, `setPaintPreview`, `setFloorPreview`, `setGaragePreview`, `setPorchPreview`, `setRoomOverlay`, `setBuildGrid`, `setHoverTile`, `setSelectedSim`, `setSpeech` (viseme track + start time on `performance.now()/1000` clock), `buildEffect(fx)`. All forward to `placing.ts`/`buildPreviews.ts`/`handles.ts` and call `pictureChanged()` (`PCR:4554-4642`). Data types: `types.ts:223-424`.

### 2.6 Menus' town overview (§12)
`showTown(world, minute, onStep)` A, `hideTown(glide)` A, `setTownShot`, `nudgeTown`, `zoomTownAt` (uses `pickLand`), `panTown`, `panTownView`, `dragTown` (two `pickLand`s or `rayToLevel`), `reframeTown`, `setTownNearest`, `setLotHighlight(h, snap)`, `setTownGhosts`, `setTownUses(layer, hatched)`, `onTownFrame(fn)` (per-frame label pinning after camera moved) [`game/menuScene.ts`].

### 2.7 Land editing
`landOf()` A (height field of land in view, from meta or surveyed), `setLand(land|null)`, `landChanged(rect, done)` (ground/water now; shading, grass, woods, zones over frames in `LAND_SLICE_MS`=6 ms slices), `settleLand`, `pickLand`, `setLandBrush(cursor)` [`game/landMode.ts`, `ui/screens/CreateLand.svelte`].

### 2.8 Bench / diagnostics
`memoryCensus()` (whole-scene walk, on demand), `addFrameProbe(probe)` (before/after hooks, installs per-pass draw counting only while a probe exists: `PCR:4264-4274`), `measureGpu(on, who)` (timestamp queries only while overlay or bench asks), `gpuPasses(reset)`, `benchInfo()`, `benchWorld()`, `setFixedHour(h)` A, `setFrozen(on)`, `captureThumbnail(w,h)` A (§17).

---

## 3. Data contracts in `types.ts` worth keeping exactly
- `RenderStats` (`:85-109`): backend, preset, fps, frameMs, cpuMs, drawCalls, holdStillFrames, renderWidth/Height/Scale, refreshHz, refreshDivisor, gpuMs|null, residentsMs, vram{tex,geom,total}|null.
- `FrameCounts` (`:150-172`): drawCalls, triangles, shadowDrawCalls/Triangles, mirrorDrawCalls/Triangles, lightingUpdates, gpuFrames, gpuMs, residentsMs, sunShadows{whole, moving, why}. Reused object (no alloc).
- `RenderPassInfo` (`:174-183`): per-pass w×h×samples×bytes — bench's memory-traffic model.
- `MemoryCensus` (`:116-126`), `RenderVram` (`:129-136`).
- `WallMode` (`:21`), `ViewRect`, `CameraPose` (alpha, beta, radius, target), `GameShot`, `TownShot` (focus rect, screen frame, alpha/beta/zoom/drift/sway/duration/minute), `LotHighlight`, `TownGhosts`, `LandCursor`, `PickResult`, `BuildingHit`.
- `birdActivity(hour)` (`:36`) shared by renderer and audio; `resizeKey` (`:269`); `STOREY_HEIGHT = 2.8` (`:928`).
- `RendererDeps.backend: 'auto'|'webgl'` (`:197`) — **WebGL2-only, drop**. `Shading: 'soft'|'classic'` (`:205`) — both shading models are switchable live (`configure`).
- `LiveRenderOptions` (`:208-221`): resolution, cameraSensitivity, fpsCap, reducedMotion, shading.

---

## 4. The frame loop (`PCR:1259-1349`)

Driven by `FramePacer.requestAnimationFrame(this.frame)` (re-armed first thing). Order, exactly:

1. Covered by a menu: skip unless `coveredFrames` > 0 or a `framesRendered` waiter exists (`:1263-1266`).
2. `dt = frozen ? 0 : min(time − lastTime, MAX_FRAME_MS=100)` (first frame 16.7) — a stall isn't a jump (`:1269`). `shownDt = held.holding ? 0 : dt`; `shownMs += shownDt` (clock for wind, clouds, marker bob: stops while frame is held, `:1273-1274`).
3. Reset per-frame draw counters (`device._drawCallsPerFrame = 0`; probes: `drawCounts.reset()`), because draws made between frames (held reflections, save picture) were otherwise booked into the next frame (F3 showed 1,483 vs ~1,000; `:1278-1280`).
4. Probes `before(start)` (bench moves the camera here).
5. **`onFrame(pacer.frameTime)`** → session: snapshot sync + `renderer.update(frame)` + `setHeldObject` + build handles + audio/voice/director (§6). `updated` timestamp taken.
6. Town mode → `townFrame(dt)` (§12); else `orbit.step(dt, max(0.05, dt·60/1000))` (inertia normalized to 60 fps) + `roamFrame(dt)` (flight/glide, shadow square follow, town-view LOD, street per-frame, landscape tiles/impostors, chunk streaming, focus lot, watch rect; `PCR:1575-1626`).
7. `sunShadows.frame()` — decides whether the sun map is redrawn this frame (rate-limited).
8. `applyCamera()` — pose from town rig / walk eye / orbit; town-view planes, fog, sky reach, haze; copies VP for `townView.project`; writes `townView.blend/radius/target` (`PCR:1398-1436`).
9. `pushGrass(dt)` — residents on the ground, ranked by eye distance, push the lawn (`PCR:4458`).
10. `lot.frame(shownDt, townMode)` — sky dome follows camera, cloud shadows, grass in view.
11. `updateCutaway()` (game only) — 4 look bits from camera alpha (±0.3 thresholds), change-detected, into `lib.wallCut.look` uniform; wall items and the street's lot cut with it.
12. `placeMarker()` — selection marker faces the camera after this frame's input.
13. `handles.frame(eye)`.
14. `townListener()` (town) or `onView()` (game) — UI placed over the view now matches the picture.
15. `app.update(shownDt/1000)` — PlayCanvas component/scene update (transforms, anims).
16. `mirrors.frame(characters, simCount, townMode)` — picks mirrors, decides redraws.
17. `holdIfStill()` — sets `held.active/settleMs/motionMs` (§7).
18. Warm-up frame setup if pending (`warmFrame`, returns undo; §14).
19. `if (held.draw(waiters || warm)) app.render()` else drawCalls = 0. Undo warm in `finally`.
20. Exceptions: first logged; 60 in a row → `onFailure('frames')`; frame dropped (`:1317-1321`).
21. Resolve `framesRendered` waiters; `framesDrawn++`; `cpuMs` EMA α=0.1 (main-thread time of whole frame incl. game update); `frameMs` EMA α=0.1 of dt; probes `after(start, updated, end, counts)` with per-pass counts (`:1322-1348`).

**Hard for the new design:** the sim-driven `update` runs *inside* the render frame on the same thread today, and UI (`onView`, `townView.project`, Svelte tags, audio) needs the camera of *this* frame synchronously. In a render worker, the camera pose must be computed where input lives (or mirrored back each frame), so `project` stays exact for DOM overlays (bubbles, tags, pins) — otherwise overlays lag the picture by a frame.

---

## 5. Frame pacing and clocks

### `FramePacer` (`render/shared/pacing.ts`)
- Cap in **whole display refreshes**: draws every `divisor`-th rAF counted from the last drawn (`:121-135`), avoiding 1-2-3 refresh judder of accumulate-time caps (`:1-17`).
- `pacingDivisor(cap, hz) = max(1, ceil(hz / (cap·1.25·1.02)))` — a cap may round **up** to 25 % (60→72 on 144 Hz, 60 on 120, 75 on 75; 30→36 on 144) (`:19-35`).
- Refresh rate measured from rAF gaps: 64-sample ring, first estimate at 16, every 32; gaps outside 2–50 ms ignored; `refreshInterval` = mean of gaps within [0.75, 1.5]× the 10th percentile (`:23-52, 137-151`); ignore drift ≤0.5 %.
- `manual(on)` / `release(time)` for on-demand frames (§ fixed-step). `frameTime` = rAF timestamp → passed to `onFrame`.
- Cap applies in menus too (held frames make a separate menu cap pointless; `PCR:4189-4191`).
- Worker note: `requestAnimationFrame` exists in dedicated workers with OffscreenCanvas (Chrome); the rAF timestamp semantics must be the same; `refreshHz`/`divisor` are in `RenderStats`.

### `frameClock.ts`
- `frameNow()` = fixed time or `performance.now()`; used by everything drawn **at its own rate** (sun/lamp shadow maps, reflections, lit windows, held frames, focus-lot settle) so fixed-step playback is deterministic (`:1-24`).
- `fixedStart()` = ceil(max(now, latest)) + 1000 ms (`:31`).
- `frameRandom()` / `restartDice(on)`: deterministic `mulberry32(1)` dice for eye-only randomness (bird glances/hops) in playback (`:35-49`).
- `framesOnDemand(true)` restarts clocks; `restartClocks` zeroes `shownMs`, characters', lot's, birds' clocks and dice (`PCR:1122-1140`); `restartLife` rebuilds characters and re-settles birds (`PCR:1142`). Session: `stepMode` / `step` advance the sim N ticks then `drawFrame(from + tick·1000/tps)` (`session.ts:2262-2310`). **Bench determinism depends on all of this** (two runs must draw the same counts).

---

## 6. `update(frame)` — per-frame, sim-driven (`PCR:3117-3187`)
Order: minute (or `?hour=` fixed) and weekday from header → `regroundPlaced()` (things placed on the land re-grounded when land version changed) → *return if town mode* → flats re-ask every 250 ms → `gamePaused = speed==0` → **lighting step** (§13) → `findDarkRooms` (rooms asleep/awake/occupied, movers' cells; neighbours' houses every `NEIGHBOURS_EVERY_MS`=250 ms) → `lamps.frame(dt, dark, awake, target)` (lamp fades, which cast shadows) → `swingDoors(playbackRate)` (doors/gates swing for residents going through, emit `doorSounds`, hand reach in `doorHand[]`) → walk eye **or** (director/follow `steerCamera`, `settleTarget` (target y eases to ground over 0.25 s), `keepCameraClear` (eye ≥4 m over land, tilt up 0.03 rad steps ≤20)) → `lot.update(frame)` (object clips, screens, fire flicker; true → mirrors + held-frame changed) → `placing.frame(dt)` → `updateSims(frame)` → `cars.update` → `updateTownMovers` → `findTownUp` (far houses lit as people get up/go to bed) → `signals.update` → sun-shadow invalidation (`moved(false)` for still casters moved; `posed()` for movers-only redraw) → `birdLife.update` → town-whole switch at `radius > TOWN_FROM` (house walls up + roof on, all storeys) → roof visibility (`ROOF_MIN_DISTANCE`=15 m).

`updateSims` (`PCR:3189-3231`): sim count capped `MAX_CHARACTERS`; `simViewProj = camera.viewProjection()`; `characters.update(frame, simInView, shadowMatrices, storey, doorHand)` poses into **the pose texture**; contact-shadow blob matrices zeroed past `FAR_SHADOW`=40 m off-lot; chairs pulled; ridden bikes hidden; rest props; `sunShadows.posed()` + `lamps.residentsMoved(rooms)` only if a resident posed **where it casts into the map**; blob `Instances` count/matrices uploaded (`MAX_CHARACTERS` capacity, no cull).
`simInView` (`PCR:788-811`): drawn if on viewed lot (+2 m), else outdoors within `quality.residentRadius` (90/140/200 m) of target, not indoors on other lots, and inside a CPU frustum test of a point 1 m up with 15 %/30 % slack. `?residents=lot`, `?diag=nosims`.
→ **GPU-driven candidate**: this per-resident visibility + pose + contact-shadow matrices is exactly the compute-cull + storage-buffer path; the sim positions are already in a SAB.

---

## 7. Redraw policy: held frames and `pictureChanged`
- `HeldFrames` (`render/pc/heldFrames.ts:1-23`): a still view is drawn once and **not drawn again** (canvas keeps its last texture: no culling, no draws, no GPU). Detects by itself: camera pose/lens/layers/size, sun way + colour, fog + fog start, clear colour, any draw added/removed on a layer, file/texture arrival, page shown again. After a change: `SETTLE`=3 more frames and `settleMs` more. `draw(wanted)` always draws when a waiter wants a frame.
- Policy set each frame by `holdIfStill` (`PCR:1358-1374`):
  - Town mode: held unless flying in, a world builds, or the overview builds; `settleMs = 0`.
  - Game: held only if **paused** and no world build/stream/warm-up; `settleMs = GAME_SETTLE_MS`=250 ms (longer than slowest own-rate redraw: Low's sun/lamp maps 15 Hz, reflections 10 Hz).
  - Water in view (`landscape.waterInView(frustum)`): held view redrawn every `WATER_FRAME_MS`=33 ms (30 Hz) so water keeps flowing.
  - Paused but changing in place: posed resident (lips, look), thing in hand / build effects, pending sun-map redraw → `held.changed()`.
- `pictureChanged()` (`PCR:1382`) is called by every setter (previews, storey, wall mode, selection, speech, walk look, follow, game shot, items, lamps, curtains, configure, setWorld), by lamps' `onChanged`, sun map `onMoved`, lot clip updates, cars/signals moved, street window lights by the hour, roam chunk changes.
- Measured (commit 8bcccaf48, 2026-11-14): paused village, camera still: before 545 draws, 3.3 ms GPU (WebGPU) / 5.4 ms (WebGL2) per frame, 31–55k draws/s; held: 0 draws, no GPU work; main thread 3.4–4.7 → 0.4–0.5 ms/frame.
- Preset: `holdStillFrames` true on all three (`render/quality.ts`); `?snapshot=0` off.
- **wgpu note**: holding relies on not calling `getCurrentTexture()`/present on a frame; WebGPU canvases keep the last presented texture — OK with OffscreenCanvas in a worker as long as no frame is submitted. `RenderStats.holdStillFrames` reports it.

---

## 8. Camera

### Orbit pose and controls
- Engine-neutral `OrbitControls` (`render/shared/orbit.ts`, port of Babylon `ArcRotateCamera` input/motion, exact same numbers since 0.3.2): eye = target + r·(cos α sin β, cos β, sin α sin β), left-handed game space. Tuning (`PCR:1074-1080`): wheel 0.012, panning 90, `mapPanning`, panRadius 24, inertia 0.82 (rotate + pan). `configure` scales angular 1000/s, panning 90/s, wheel 0.012·s by camera sensitivity (`PCR:4180-4183`). Inertia normalized to 60 fps reference.
- Limits: `RADIUS_LIMITS` [6, 95] for play, but the orbit is built with `TOWN_RADIUS_LIMITS` (zoom out to `TOWN_MAX`=900 m) and `BETA_LIMITS` [0.3, 1.35] (`render/shared/lens.ts:9-14`, `PCR:486`). `DEFAULT_ORBIT` α −0.62π, β 0.86, r 24.
- `orbit.shape = townOrbit(...)` past `TOWN_FROM`=120 m eases tilt, pan bounds, zoom pace; `panBounds(world)`; `checkLimits()` (`PCR:2210-2215`).
- Lens `LENS = {fov 0.7 rad, near 0.3, far 1600, nearShare 1/50}` (`lens.ts:16`): near plane = max(0.3, r/50) — roads 1.2 cm over ground z-fought from 200–300 m at 0.3 m. Big world: far = `openWorld.far` (Low 1800, Med/High 2600; `PCR:2219-2220`).
- Town-view blend `townBlend(r) = smoothstep(120, 400, r)` (`lens.ts:27-31`). `applyTownCamera` (`PCR:1449-1475`): for blend>0 near = `townNear(r, clearance, blend)`, far = `townFar(...)` past the whole world, sky dome pushed out (`lot.skyReach`); fog density from `townFog`/`menuFog`/`edgeFog` (thin from well past the town, thick enough at the land's edge in view; mountains ×0.35), fog start `setFogFrom` (shader uniform, only if moved >5 cm). Changes only applied if >1 %.
- `hazeWorld` (`PCR:1486-1505`): when the eye is outside the landscape, a `LandHaze` closes the land's cut edge in haze colour (`cutInView`); nothing done when eye over land (the normal case).
- `GameCamera` (`render/pc/camera.ts`): `setPose` (with optional view offset in view units for menus' framing, `viewShift`), `setPlanes`, `eyeInGame`, `forwardInGame`, `ray(sx,sy,w,h)` (from near plane, game space; uses last frame's projection, current pose), `viewProjection()` (shared array), `viewProjectionInto(out)`, static `projectWith`, `project`. No allocations.

### Rigs and modes
- `GameCameraRig` (`render/shared/cameraRig.ts`): director shots — glide `GLIDE`=2.6 s default with `ease`, log-lerp radius, `angleDelta` alpha; then exp follow `FOLLOW_LAG`=0.9 s with `drift` rad/s; follow residents' centroid via `simHead`; `keepUp` ≤`FOLLOW_GAP`=1.2 m once caught (at speed 4 easing alone trails 22 m); target y on ground; `stopInput()` every frame (no leftover inertia). Player input → `release()`. Pure arithmetic on preallocated poses.
- `OverviewCamera` (`render/shared/overviewCamera.ts`) for menus: shot glide, nudge/zoomAt/pan/panView/drag/reframe, bounds, `ground` for clearance.
- Walk mode (`PCR:537-545, 1933-1959`): eye at resident head −0.12 m, target 0.3 m ahead by heading/pitch, orbit target follows for building/lighting; orbit disabled.
- `Flight` glides (`flyTo`, `glideTo` from town view descends by a share of height/s; `townArrival` radius); `Roam` (focus lot by dwell; chunks streamed; pinned while following/director/flight).
- `aimAt` turns camera to a point keeping the eye (first world). `framingAlpha` turns to the lot's entry side −0.12π the first time it's shown (cutaway opens the front wall), not for roamed lots (`PCR:2361-2389`).

---

## 9. Space and datum (`render/pc/space.ts`)
- Game space left-handed y-up (x east, z north, yaw clockwise from above). PlayCanvas is right-handed → **one world root scaled (1,1,−1)**; engine flips winding for negative scale. Only cameras, lights, rays, projected points, mirror planes are converted (`toEngine`/`toGame` negate z) (`space.ts:1-31`). A new renderer can simply **work in game space** with a handedness-aware projection; delete the mirror and every `-z` conversion (`camera.ts:88-89, 132-133, 160, 178`, `PCR:803, 3492`).
- **Datum** (`space.ts:33-46`): on a land the town follows, the viewed lot's pad height `padY` — world root lowered by datum, lot root raised by it, so the viewed lot is at engine y=0 (picking planes, shader heights, lot camera unchanged). All heights the renderer hands out (`heightAt`, `simHead`, camera target) are engine heights (game − datum). `applyDatum` shifts the orbit target by old−new in the same frame (no jump), then `settleTarget` eases (`PCR:4511-4529`). Menus' town draws at datum 0 (`PCR:3958-3962, 3980`). Rationale is float precision/plane simplicity; with a fresh renderer, consider camera-relative rendering instead but keep the outward contract (heights relative to the datum).

---

## 10. World build pipeline (`setWorld`, `PCR:2016-2340`)
- `?landFixture=` dev relief/river/island (`PCR:2019`).
- Big world with no view: view = current or nearest lot (a whole big world in full detail = hundreds of MB; Low's merged object shadows alone 260 MB **lost the WebGPU device**; `PCR:2025-2027`).
- Decision ladder (`PCR:2024-2055`): roads/bridges changed → full build; `patchable` (`unpatchable` returns reason: never built, building, town, storey, view, flats, size, storeys, `lotVersion`, garages, porches, object count, any object changed by `sameObject`, sims) → `lot.patch` in place (objects' clips/open state/growth/picking boxes), **no rebuild** (the common case: the sim sends a world for every door); only residents differ → `buildSimsOnly` (big world previously rebuilt lot+street+cars+birds: 70–110 ms frames); else full build. Builds serialize (`worldBuilds`), only the newest queued world is built.
- `buildWorld` order: sun shadow square round lot (r = half-diagonal + `SHADOW_MARGIN`=10 m) → camera placement → pan bounds/orbit shape/world reach (`landscapeRing`) → stream on for big worlds or `?stream=1` → far plane → roam bounds (+300 m) and focus → flats/closed parts → initial chunk set for the framing alpha → `viewOnRoads` → **`lot.buildNature`** (landscape, country roads) → datum → **lot layer only if `lotKeyOf` changed** (JSON key of meta/walls/openings/diagonals/floors/fences/plots' house+roof/household plot/house objects; memoized by reference: buying/selling/moving furniture keeps the house) → `buildStreets` (lot paths, fields, paving as vertex-toned flat meshes) → `buildLot` (house every storey, pit) → fences + other lots' gates → room lights → **`street.build`** (neighbours, chunk-streamed) → land solve if roads taken (queued behind build/warm-up) → cars → town-view ground map bake → objects + parked rides in parallel → mirrors → **`buildSims`** → lids, wall mode, storeys → birds (first game build waits ≤`BIRDS_WAIT_MS`=3 s) → focus-switch timing for bench.
- **Time slicing** `pace()` (`PCR:2391-2406`): yields via `rAF → setTimeout 0` after a slice of main-thread time: `BUILD_SLICE_MS`=8 ms default; `ROAM_SLICE_MS`=4 ms when the camera roams (a stolen frame shows); `COVERED_SLICE_MS`=40 ms behind loading screen/warm-up (at 4 ms the first build ran ¼ of the time; bar still moves ~20 fps); `AGAIN_SLICE_MS`=32 ms when rebuilding the menus' town over itself (at 8 ms an edit's town took 2× as long). Superseded roam builds throw `BuildSuperseded` and restart lot layer (`PCR:2405, 2129`). Street streaming has its own 4 ms slices (`PCR:1916`).
- **For the new renderer**: in a worker these slices stop stealing the UI thread, but still steal render frames — keep slicing (or move builds to yet another worker/compute, upload via staging rings). Mesh generation is mostly TS today (`render/shared/*`), art in Rust (`crates/art`).

---

## 11. Streaming, roaming, watch rect
- `roam.update(...)` with target, radius, alpha, horizontal FOV each frame; returns changed chunks → `street.setChunks` + `streamStreet()` (serialized, `streamDue` coalesces), `viewOnRoads` (cars, parked rides, signals shown only in chunks whose roads are drawn), `reportWatch` (`PCR:1600-1626, 1849-1914`).
- Watch rect = bounding box of streamed chunks (`CHUNK` from `shared/chunks.ts`), clamped to world, tight ±1 chunk at super speed; sim's detail area = rect ±`DETAIL_MARGIN`=5 m also given to characters (out-of-area residents catch up in jumps, hidden).
- `followShadows` (`PCR:1805-1832`): sun shadow square = lot (when target within lot+4 m) or roam square snapped to 8 m, half side `clamp(0.9r+15, 30, 70)` m, compared numerically (no key alloc per frame), relief-aware depth (`reliefRound`).
- `quality.openWorld` per preset: stream share (Low 0.7), farCull (450/650), woodsFar (400/560), woodsCell (128/256), flowersFar (120/170), tiles LOD distances ([150,350]/[200,460]), far (1800/2600) (`render/quality.ts`).

---

## 12. Menus' town overview mode
- `showTown` (`PCR:3553-3602`): ticketed queue, only newest built; `TownOverview` on its own **town layer** (`overview.ts townLayer`); landscape `useNature('town', ...)` and overview build run concurrently (`both`) because landscape waits on render-data workers; lawn refit; `LandHaze`; ghosts + uses drawn; `enterTown` (`PCR:3946-3972`): orbit pose copied to town pose (datum to 0), layers swapped, sun on town layer only (`showLayers`, `PCR:4028-4046`: camera keeps Depth, Immediate, UI layers), `sunShadows.setOverview(true)`, birds town mode, hover tile off.
- `townFrame(dt)` (`PCR:4048-4082`, allocation-free): rig frame (dt ≤0.1 s), highlights eased (`overview.frame`), ghosts/uses re-meshed when on-screen metres-per-pixel crosses a step, light eases to goal minute (~2 s: step = max(0.5, |Δ|·min(1, dt/600))), `overview.setTime(minute, MENU_WEEKDAY=2)` (shops open), `held.changed()` on any of those.
- `hideTown(glide)` (`PCR:3604-3623`): optional fly-in `townRig.glideTo(game pose)` (host uses `FLY_IN`=1.3 s, timeout +0.6 s), then `leaveTown`: datum back, fog reset, lighting reapplied, cutaway reset; **`releaseTown` after `TOWN_RELEASE_MS`=1 s** (destroy ~20 ms; a Big world's overview is ~800 MB heap, 230 MB buffers, 130 MB GPU: `PCR:3998-4026`).
- Warm-up can temporarily show the game behind the town (`showGame`, `PCR:3438-3449`).
- Host flow (`host.ts:157-190, 271-316`): `configure` → `showTown` → `framesRendered(2)` → `app.liveBackdrop = true`; on start: same town + not reduced motion → `hideTown(1.3)`; else veil 260 ms, `hideTown(0)`, `framesRendered(3)`, `session.reveal()`. Menu still: `menuScene.ts:183-186` `framesRendered(2)` then `captureThumbnail(window size × dpr)`.

---

## 13. Lighting update policy (`applyLighting`, `PCR:3479-3537`)
- Called when the clock moved ≥`LIGHT_STEP`=0.5 game min (at speed ≥3: max(0.5, preset `lightingStep`): Low 10 min) and ≥`LIGHT_MIN_MS`=100 ms since last (`PCR:3129-3140`). Measured reason: at speed 5, 20 updates/s pushed CPU p95 to 4.7–6 ms vs 0.3–0.4 (quality.ts `lightingStep`, P1-11).
- `lightingAt(minute, LOOK)` (`render/shared/environment.ts`) → sun direction/colour/intensity, sky & ground fill, env intensity, clear colour, exposure, lamps level. `?lightmix=sun,sky,env` dev scaling.
- **Sun map redrawn only if the sun turned** (`sunTurned` with step hysteresis; night moon stands still) — colour-only steps don't redraw shadows; mirrors always told.
- Colour handling quirks: look colours are linear; PlayCanvas linearizes what it's given, so intensity is folded into colour (`gammaColor`) and fog is "linearized twice" to match the tuned look (`PCR:3507-3518`). **The new renderer must reproduce the *resulting* values, not the API** (capture reference numbers).
- Also sets: sky fill (hemispheric), env IBL intensity, fog colour, camera clear colour, post exposure (`l.exposure × LOOK.exposure`), `applyUnderLight` (basement/windowless dimming: `WINDOWLESS_SKY/ENV`=0.12, `BASEMENT_SKY/ENV`=0.35, night gain ≤12 vs `NOON_SKY_LUMA`, moonlight grade ×0.3 in basement; `PCR:269-277`), lot sky/night clips, ghost light, lamps, window emissive (glow = clamp((lamps−0.35)/0.5)², ×1.6; inner pane `(1−lamps)·0.9+0.05` × clear colour), street/town buildings/signals/overview night, garden pools.
- Counted in `FrameCounts.lightingUpdates`. `setFixedHour` lights at once and re-settles birds (bench).

---

## 14. Pipeline warm-up (`warmGame`, `PCR:3251-3449`)
- Why: PlayCanvas compiles shaders / makes WebGPU pipelines in the frame first drawing with them — tens of ms each, hundreds in the first play frames. `?diag=shaders` logs any made in play (`ShaderWatch` phases warm-up/town/game).
- Steps: if in town, pose the game once (`update(frame)` with town mode off); **warm frame** drawn with `ParallelPipelines` (`render/pc/parallelPipelines.ts:1-14`): cache misses made via `createRenderPipelineAsync` all at once with stand-ins, draws using stand-ins skipped, frame drawn again in full if any were made. Measured: 160 cold pipelines **9.9 s parallel vs 69.6 s serial** (M3 Pro, Chrome 156, Metal, 2026-11-24; a first game had taken ~50 s with frames withheld). Then woods' impostors baked + drawn; then big worlds: `setWorld` to `WARM_LOTS` representative lots (`warmLots`, chosen by new kinds gained), each warm-drawn, then home again (~1 s more load). `?diag=nowarm`.
- `warmFrame` (`PCR:3342-3377`): frustum culling off; sun map redraw; `drawHidden` enables every disabled non-light/non-camera entity, every invisible mesh instance, and instanced draws with count 0 → 1 (`PCR:3379-3413`); `drawRedCopies` draws the placement ghost's red material over one mesh per **vertex layout** on the over layer (`PCR:3415-3436`); mirrors warm (targets + clip-plane variants); lamp shadow pass; post passes idle by day (bloom). Undo restores all, redraws sun map, `held.changed()`.
- Session warm also renders `WARM_FRAMES` more and one `captureThumbnail` to compile the thumbnail's target/chain (`session.ts:2257-2259`).
- **On raw wgpu**: we own the pipeline cache — enumerate every pipeline key (vertex layout × material variant × pass kind × MSAA × target format × define set like shading soft/classic, cutaway, cloud shadows, finish layers, lamp shadow count) up front and build them all with `createRenderPipelineAsync` at load (and persist nothing — browser caches). The "draw hidden things once" trick goes away when pipelines are created from a static table instead of on first draw. wgpu's Rust API exposes only sync `create_render_pipeline` on web (maps to sync `createRenderPipeline`); async creation needs a JS/`web-sys` call to `createRenderPipelineAsync` — **plan for this explicitly** (it is the 7× cold-start win).

---

## 15. Device, engine, app, layers
- `pc/engine.ts`: imports PlayCanvas's **release build by path** because the package's `development` export (picked by Vite dev) wraps every WebGPU draw in validation error scopes (a GPU-process round trip each: a few fps on a full scene) (`engine.ts:1-9`). Lesson: no per-draw error scopes in dev either; use `pushErrorScope` only around creation.
- `pc/device.ts`: `createDevice` tries WebGPU only if `navigator.gpu.requestAdapter()` succeeds and WebGPU hasn't failed this session (`shared/gpu.ts` `webGpuFailed`); falls back to WebGL2 and notes it (toast in `host.ts:441-444`) (`device.ts:27-44`). `powerPreference: 'high-performance'`, no canvas MSAA (only the last fullscreen pass hits the canvas; scene MSAA/FXAA in post), `alpha` for preview stages (premultiplied), `maxPixelRatio = 1` (renderer sizes itself). **WebGL2 fallback: drop**; new failure path = "WebGPU required" screen.
- `releaseTextureSources` (`device.ts:65-80`): every texture's `ImageBitmap` released after upload (browser image memory invisible to counters); reload on `devicerestored`. In wgpu: decode → `copyExternalImageToTexture`/`write_texture` → drop source; device loss is fatal anyway (`devicelost` → crash screen).
- `createApp` (`device.ts:83-97`): PlayCanvas app with only Render/Camera/Light component systems and Container/Texture handlers; **its own rAF cancelled** — PCR calls `app.update` and `app.render` itself, paced.
- `createSideApp`/`destroySideApp` (`device.ts:108-131`): second app for previews without stealing the page's current app. `destroyApp` force-loses WebGL2 contexts (drop).
- `pc/layers.ts`: `ShadowOnly` layer (draws only cast the sun's shadow: woods drawn whole for the map while the camera draws them in groups, the house's lid, Low's merged object shadows; `:12-27`); `BuildEffects` layer inserted in the transparent list just before the world's blended draws (`:37-47`); `BuildOver` layer before Immediate: thing in hand drawn over everything, **depth cleared at layer start** only when it has draws (`EVENT_PRERENDER_LAYER` → `device.clear(depth)`; a layer's own clear isn't honoured under `CameraFrame`), lit by all world lights (same light clusters) (`:61-82`). Plus PlayCanvas World, Depth (contact-shading pre-pass), Immediate, UI, Skybox (removed from the camera: the sky is the game's own dome, `PCR:944-946`), town layer.
- **Pass order to rebuild**: sun shadow map (+ moving-casters-over-cached-still-casters copy), lamp shadow atlas, mirror reflections (each a full scene pass with clip plane, at `mirrorScale`), depth pre-pass (contact shading, Med/High), scene (opaque → build effects → blended → over-layer with depth clear → immediate), post (image processing, night grade, bloom, FXAA on Low) to canvas.

---

## 16. Resolution, stats, GPU timing, bench
- `renderScale(heightDevicePx, resolution) = min(1, lines/height)`; lines ∈ {720, 1080 (default), 1440, 2160}; never above the screen; browser upscales; UI stays native (`render/shared/resolution.ts:11-29`). `applyResolution`: `setCanvasResolution(FIXED, round(cssW·dpr·scale), round(cssH·dpr·scale))` on ResizeObserver, window resize, DPR change, configure (`PCR:4197-4204`). Worker: OffscreenCanvas width/height set by the worker from forwarded sizes.
- `stats()` (`PCR:4206-4224`): fps from EMA frameMs; cpuMs EMA; drawCalls of last drawn frame (0 when held); refreshHz/divisor; gpuMs = recent ~60-frame average only while measured; residentsMs; vram from engine counters (tex, vb+ib, ub, sb).
- `GpuTiming` (`render/pc/gpuTiming.ts:1-26`): WebGPU `timestamp-query` per render pass, frame = first pass start → last pass end (passes overlap); passes named by target (`canvas`, `shadow`, `mirrorN`, `scene`, `imageProcessing`; `PCR:4300-4308`); frames >1 s dropped. WebGL2 whole-frame timer (drop). `DrawCounts` per pass kind (0 main, 1 sun shadow, 2 mirror) only while a probe is installed. `ShaderWatch` counts shaders + pipelines (must be 0 in play).
- `benchInfo()` (`PCR:4335-4387`): passes with w/h/samples/bytes (shadow map depth-only; canvas 4+4 bytes), engine/backend/GPU adapter info, timer availability, render size/scale/DPR, quality incl. mirror capacity/postSamples/fxaa, diag flags, world dims/size/areas, street stats, focus-switch latencies (last 100), building state, scene counts (meshes, enabled, active, materials, lights, lampsLit, shadowCasters + triangles, nature meshes/instances, textures, residents, residentsDrawn, mirrors live/spots/draws, sunShadowDraws whole/moving/why/by, nightGrade, lightingUpdates, shaders, pipelines). **Bench fingerprint = equal counts → same scene; keep field meanings** (they compare back to 0.3.2) or version them.
- `memoryCensus` (`pc/memoryCensus.ts`): buffers by kind (CPU copy vs GPU, released), CPU texture levels, model files' piece/clip bytes, geometry by owner (entity three levels under root). Installed globally by host (`host.ts:438`).

---

## 17. Screenshots / thumbnails (`captureThumbnail`, `render/pc/thumbnail.ts:1-24`)
- Own camera + render target + its own attachment of the post chain (`PostProcessing.attach`: MSAA scene as the preset says, image processing, night grade, Low's FXAA), drawn **in the renderer's next frame before the game camera** (WebGPU gives the canvas a new texture each frame: a picture-only frame would blank the screen); asks for a frame even behind a menu (`wantFrame` → `framesRendered(1)`); sun map redrawn for both cameras (fitted per camera); read recorded at end of that frame (`copyTextureToBuffer`, top-down; WebGL2 `readPixels` bottom-up — drop), JPEG q 0.8 data URL. Drawn at its own size (not downsampled).
- Callers: save picture (`session.ts:1358`, within `THUMBNAIL_WAIT_MS`), blueprint (`:1084`), debug report screenshot at canvas size × min(dpr,2) (`:1170`, `host.ts:367`, within 4 s), menu still at window size (`menuScene.ts:186`), warm-up (`session.ts:2259`).
- Worker: `OffscreenCanvas.convertToBlob({type:'image/jpeg', quality:0.8})` on a small OffscreenCanvas, or map buffer → encode; return Blob/URL to main.

---

## 18. Settings (`configure`, `PCR:4171-4195`) and the quality knobs read here
- `shading` soft/classic: a define on every lit material → recompile (`lib.setShading`); `?look=` overrides. Resolution, fpsCap (pacer), cameraSensitivity (orbit), reducedMotion (wind, clouds, characters, placing, birds calm, marker bob, water quarter speed).
- Quality fields used directly by PCR: `cloudShadows` (Low: shaders built without, before first material: `PCR:891`), `anisotropy`, `finishLayers`, `msaaSamples`/`webglMsaaSamples` (`samples` getter `PCR:4287`), `leanTargets`, `contactShading`, `shadowMapSize`, `shadowRate`, `characterShadows`, `birds`, `streetLod`, `streetShadows`, `openWorld.*`, `mirrors`/`mirrorScale`/`mirrorRate`, `holdStillFrames`, `lightingStep`, `residentRadius` (full table with measured costs: `render/quality.ts`). Low: 1024 map 15 Hz, FXAA, lean 11/11/10 targets, no clustered lamps, no lamp shadows, no character/street/landscape shadows, merged object shadows, street LOD 1, no ambient clips, 6 birds, 90 m residents, open world reduced. High: 4096 map, 4 lamp shadows, 2 mirrors at 0.75 every frame.
- URL/diag flags touched here: `?renderer=webgl` (drop), `?hour=`, `?debug`, `?stream=1`, `?residents=lot`, `?landFixture=`, `?lightmix=`, `?look=`, `?quality=`, `?shadowrate=`, `?msaa=`, `?snapshot=0`, `?diag=freeze|shaders|nosims|noshadows|wholeshadows|nolamps|nomirrors|nolayers|notown|notownwoods|notownbuildings|notownground|noimpostors|nowarm|noao|noclouds|linear` (`benchDiag`). Tools and benches rely on them; keep them or map them.

---

## 19. WebGL2-only branches in this scope (drop)
`RendererDeps.backend 'webgl'` (`types.ts:197`); `?renderer=webgl` + `forceWebGL` (`PCR:888`); WebGL2 fallback, `noteWebGpuFailed`, the toast (`device.ts:28-39`, `host.ts:441-444`, `MainMenu.svelte:15`, Settings › renderer option `SettingsPanel.svelte:374`); `webglMsaaSamples` (`quality.ts`, `PCR:4287-4289`); `SamplerCheck` (WebGL2 texture-unit audit, dev; `PCR:895-897`); `destroyApp`'s `WEBGL_lose_context` (`device.ts:120-124`); `stats().backend` 'WebGL2'; GpuTiming's disjoint-timer path; thumbnail's bottom-up row flip; the fresh-canvas-on-API-change reason (`host.ts:139-146`, still needed to recreate the renderer, not for API switching); `ParallelPipelines` no-op path. Comment in `warmFrame` about WebGL2 `asyncCompile`.

---

## 20. What is hard to rebuild on raw wgpu / in a render worker

1. **Synchronous read-backs from the main thread** (§2.4): `pick`, `pickPlane`, `pickOnWall`, `handleAt`, `buildingAt`, `pickLand`, `project`, `townView.project`, `simHead/Spot/Stride`, `heightAt`, `gust`, `birds`, `doorSounds`, `stats`, `cameraPose`, `settleLand`. None touches the GPU today, all are CPU math over renderer-owned state. In a worker split they must become either (a) a **main-thread mirror** in shared memory (camera VP + pose per frame in a SAB written by the render worker / or computed on main where input lives; resident heads/strides; pickable boxes; land height field — already a typed array) so they stay synchronous, or (b) async APIs, which breaks every caller (build mode drags, audio, Svelte tags). Recommend (a): a small "render mirror" SAB, seqlock-versioned, one frame latency at most, and the camera computed on the main thread (orbit controls stay there with input) and posted to the worker so DOM overlays match the picture exactly.
2. **Per-frame ordering coupling**: `onFrame` (sim interpolation + update) → camera → `onView` (DOM overlays) → draw, all in one rAF. Split: main thread does input + camera + overlays at rAF; render worker reads the snapshot SAB itself (sim positions already shared) and the camera from the mirror. Fixed-step playback (`drawFrame` returns whether a frame was drawn, sync) must become a round trip the bench awaits.
3. **Held frames**: change detection today scans PlayCanvas state (layers' draw lists, light, fog, camera). With our own renderer, make "dirty" explicit: every setter, every buffer upload, camera/light change bumps a frame-dirty counter; held = no submit and no `getCurrentTexture`.
4. **Pipeline warm-up**: needs `createRenderPipelineAsync` (not in wgpu's web backend sync API) and a complete static enumeration of pipeline variants (§14).
5. **Thumbnail/screenshot**: extra camera rendering through the same post chain into an offscreen target in the *same* frame, readback mapped async, JPEG encode (OffscreenCanvas `convertToBlob`).
6. **Sliced world builds** (§10): cooperative yielding with budgets 4/8/32/40 ms by context, supersede on roam; in Rust this becomes a job queue with a per-frame time budget (no `await` between slices in wasm without a JS yield; use incremental state machines).
7. **Datum / z mirror**: delete the mirror; decide precision strategy (camera-relative) while keeping the datum semantic for the API.
8. **Device loss**: today fatal → crash screen with "save and reload"; keep that (the sim worker owns the save), report via `onFailure('device')` from the worker.
9. **Two engines** (game + previews) on the same page today each compile their own pipelines; with one Rust renderer, previews could render on the same device into offscreen targets (one pipeline cache, no second device) — but must not stall game frames (today `holdAhead` defers idle previews during Live).
10. **Input in worker**: OrbitControls is engine-neutral TS; keeping it on the main thread is simplest (needs canvas DOM events) and lets `cameraPose`/`project` stay synchronous.

---

## 21. Constants (all in `PCR:171-305` unless noted)
LAND_SLICE_MS 6 · TOWN_FADE 0.03 (town buildings fade over 3 % of blend, dithered) · FLATS_ASK_MS 250 · LID_UNDER 0.02 m · BIRDS_WAIT_MS 3000 · PARSE_IDLE_MS 8 · PREPARE_AFTER_MS 150 · LIGHT_STEP 0.5 min · LIGHT_MIN_MS 100 · FAILED_FRAMES_LIMIT 60 · FRAME_WAIT_LIMIT_MS 15000 · MAX_FRAME_MS 100 · HOLD_FRAMES 2 · GAME_SETTLE_MS 250 · WATER_FRAME_MS 33.3 · SHADOW_MARGIN 10 m · CAST_SLACK 16 m (residents' shadow-only copies drawn this far past the sun square; `PCR:1022-1026`) · TARGET_EASE 0.25 s · PIT_MARGIN 0.3 m · DOOR_SOUNDS 16 · ROOF_MIN_DISTANCE 15 m · PICK_ROOF 4 m · BUILD_SLICE_MS 8 · TOWN_RELEASE_MS 1000 · MENU_WEEKDAY 2 · ROAM_SLICE_MS 4 · COVERED_SLICE_MS 40 · AGAIN_SLICE_MS 32 · WINDOWLESS_SKY/ENV 0.12 · BASEMENT_SKY/ENV 0.35 · BASEMENT_NIGHT_GAIN 12 · BASEMENT_NIGHT_GRADE 0.3 · SIM_VIEW_MARGIN 2 m · DETAIL_MARGIN 5 m · TIGHT_CHUNKS 1 · FAR_SHADOW 40 m · NEIGHBOURS_EVERY_MS 250 · pacing ROUND_UP 1.25, TOLERANCE 1.02, SAMPLES 64/16/32, gaps 2–50 ms · heldFrames SETTLE 3 · cameraRig GLIDE 2.6 s, FOLLOW_LAG 0.9 s, FOLLOW_GAP 1.2 m · lens fov 0.7, near 0.3, far 1600, nearShare 1/50, radius [6,95], beta [0.3,1.35], TOWN_FROM 120, TOWN_FULL 400, TOWN_MAX 900 · host FLY_IN 1.3 s, VEIL_MS 260.
