# Inventory: audio, voice, LLM, ML, talk

Scope: `web/src/audio` (3.0k TS lines + generated wasm glue), `web/src/voice` (2.6k), `web/src/llm` (1.5k),
`web/src/ml` (0.4k), `web/src/talk` (1.2k), `web/src/ui/sfx.ts` (consumer); `crates/sound` (9.6k Rust),
`crates/sound-wasm` (135), `crates/voice` (3.1k incl. tests), `crates/voice-wasm` (100). Paths below are relative to
`web/src/` unless they start with `crates/`, `tools/` or `web/tests/`. Numbers come from code comments and from
the memory notes `sounds-run`, `rust-port-2026-11-17`, `ml-opt-run`, `llm-device-switch` and
`model-replacement-research-2026-11-05` (M3 Pro, Chrome, ORT web 1.31.1, unless a note says otherwise).

Legend: **PURE** = plain logic, portable 1:1. **BROWSER** = Web Audio / Worker / Cache API / WebGPU / DOM.
**SVELTE** = `$state`/`$effect` runes. **RENDER** = calls into the `Renderer`.

---

## 0. What exists in Rust already, and what is missing

| Piece | Today | Pure Rust status |
|---|---|---|
| Sound synthesis (every loop, one-shot, blip, step, bird song, music, room IR) | `crates/sound` via `sound-wasm` | Done. Only the mixer/playback is TS + Web Audio. |
| Voice shaping (resample, trim, TD-PSOLA pitch/size, loudness), G2P, visemes | `crates/voice` via `voice-wasm` | Done. |
| TTS inference (Supertonic 3, 4 ONNX graphs) | onnxruntime-web 1.31.1 (WebGPU EP, wasm EP fallback) | **Missing**: needs our own inference. |
| LLM inference (LFM2.5-350M q4) | onnxruntime-web + `@huggingface/tokenizers` 0.2.0 | **Missing**: inference + tokenizer. |
| Mixer, spatialisation, scheduling, world-sound director, voice director, prompt building | TS | **Missing**: mostly PURE logic over a Web Audio graph. |
| Model fetch/cache/verify, inference scheduling, device tests | TS | **Missing**: BROWSER-bound (Cache API, fetch, Workers). |

Runtime files today: sound wasm 380 KB, voice wasm 172 KB, ORT wasm 28.7 MB (`ml/ort.ts:12`, shared cache by both
model workers, `ml/assets.ts:20-28`), voice models 98-99 MB gz (`voice/service.svelte.ts:81-86`: 132.8 MB total
download with ORT), LLM 195.5 MB gz + tokenizer 3.3 MB (`llm/models.ts:54-57`). A pure-Rust client drops the 28.7 MB
ORT wasm and the tokenizers JS.

---

## 1. Audio (`audio/`)

### 1.1 Mixer — `audio/mixer.ts` (232) — BROWSER
- Player: one `AudioContext`; three buses `effects` (UI blips), `voices`, `world` (`mixer.ts:28`), each with its own
  volume setting; music has its own volume on top of the world's loops (`musicGain` `:136`, 1 at default, 0 off, 1.67
  = +4.4 dB at full).
- Graph: bus → (world only) duck gain → `DynamicsCompressorNode` limiter (`LIMIT` threshold -3 dBFS, ratio 20, knee 0,
  attack 3 ms, release 250 ms, `:43`, built `:192-199`) → master gain → destination. Chrome's compressor adds
  ~+1.7 dB make-up and holds the first ~80 ms down (`:13-15`): a Rust limiter will not match bit-for-bit; the mix
  tests (`web/tests/sounds.test.ts`) measure at catalog level, not through the limiter.
- Ducking: while any voice clip plays, world bus → 0.5 (≈-6 dB), down 80 ms / up 500 ms (`DUCK :37`,
  `voiceSpeaking :102`), reference-counted.
- Lifecycle: context created on first pointerdown/pointerup/keydown (autoplay policy, `:206-229`) or at once when
  `navigator.userActivation.hasBeenActive` (`:66`); resumes Safari's `interrupted`; suspends when the tab is hidden,
  running `onHide` callbacks first (voices end their clips, `:213-218`); "Mute in background" fades master to 0 over
  150 ms on window blur (`FOCUS_FADE :31`, `:221`). While not running `audioContext()` returns null and **nothing is
  queued** (no burst on return).
- Debug: `mixNow()` (`:113`) → `window.__bench.mix()` (`game/session.ts:2488`): speaking count, duck level, limiter
  reduction dB, bus levels.
- Rust: all of it is a mixer you write yourself if playback moves into an AudioWorklet (see §8.1). The gesture unlock
  and visibility/focus listeners stay browser events (web-sys closures).

### 1.2 Space and acoustics — `audio/acoustics.ts` (124, PURE), `audio/space.ts` (174, BROWSER)
- Player: sounds sit left/right by screen position, get a room-sized reverb indoors, are muffled behind walls when
  zoomed into another room, fall off and dull with camera distance.
- Rules (PURE, `acoustics.ts`): `distanceGain` = clamp(near/r) to a floor at the play camera's max radius, plus a town
  murmur blend (`:24-31`, uses `render/shared/lens` `DEFAULT_ORBIT`, `RADIUS_LIMITS`, `townBlend`); `distanceCutoff`
  24 kHz·(near/r)^1.3, ≥1800 Hz (`:34`); `OCCLUDE` low-pass 1500 Hz, gain 0.63 (-4 dB), full within 10 m, smoothstep
  out to the default orbit radius (`:43-55`). `Acoustics` (`:66`) holds the room-id-per-tile map (`WorldStructure.rooms`),
  counts tiles per room (re-counted only when the array identity changes, `:77-87`), and answers `sizeAt`/`muffleAt`
  for a tile point against the room the camera looks into. Singleton `acoustics` (`:124`), read by world sounds and
  voices.
- Graph (`space.ts`): per placed sound `GainNode(wall level) → BiquadFilter lowpass (Q -3.01 dB = flat) →
  StereoPanner → bus.dry`, plus per-room-size sends (`Placed :102`). `Space` (`:30`) owns the distance low-pass + level
  (world bus only, `far`) and one `ConvolverNode` per room size, made lazily on first use from
  `roomResponse` (Rust IR, energy 1, `normalize=false`, mono-summed input, stereo output, `:56-74`). All parameter
  moves are `setTargetAtTime` with τ = 0.1 s (`EASE/3`, `:25`). `playOnce` (`:163`) = one-shot with its own
  `Placed`, disconnected 1 s after `onended` (reverb tail).
- Rooms (`kinds.ts:103-114`): small ≤9 tiles send 0.2, medium ≤28 send 0.18, large send 0.22.
- Tests: `web/tests/space.test.ts` (9: distance, walls, rooms; compares `offline.ts` rendering).
- Rust: the rules are 1:1. The graph needs our own biquad (exact `BiquadFilterNode` maths already exists:
  `crates/sound/src/dsp.rs` `node_filter`, used by `sound-wasm lowpass`), equal-power stereo panner, partitioned FFT
  convolver (IRs < 1 s; 3 IRs; per-source sends summed into one convolver per size, so cost is 3 convolvers per bus,
  not per source), and a `setTargetAtTime` one-pole smoother per parameter.

### 1.3 Synthesis bridge — `audio/synth.ts` (87), `audio/water.worker.ts` (46) — BROWSER glue
- `loadSynth` (`synth.ts:18`) inits `sound_wasm` once on the page (from `main.ts:18-20` at boot, so the first click
  has its blip) and once in the sound worker. Until loaded `synthReady()` is false: blips/steps are skipped, loops made
  a moment later.
- API (`:52-87`): `makeSound(kind, rate)` (loops, outdoors, music: stereo or mono), `monoSamples`, `blipSamples`,
  `stepSamples(surface, wear, version)`, `songSamples(bird, version)`, `roomResponse(size)`, `lowpass` (tools only).
  Each takes the context's sample rate: every sound is made at the device rate (16–96 kHz tested,
  `crates/sound/src/lib.rs:54`).
- Worker (`water.worker.ts`): makes the slow ones (water, things, outdoors, music, bird songs) off the main thread,
  serialised on a promise chain, buffers transferred (`:29-45`). If the worker's wasm fails to load it throws, and the
  page's `onerror` disposes it (`world.ts:732`) so sounds get made on the page instead.
- Perf: all ~200 sounds once at 48 kHz ≈ 4.7 s in wasm (`rust-port` note); music 10× faster after the rotation
  oscillators (`sounds-run`: music 0.10× old time, all sounds 0.41×). This is why the worker exists and why sounds are
  made lazily per kind and cached per rate (`WorkerSounds :662-740`).
- Rust: drop the wasm-bindgen boundary; call `sound::make` directly. Keep generation off the audio thread and off the
  main thread (a worker thread via wasm threads / rayon pool), cache `Vec<f32>` per (kind, rate).

### 1.4 Catalogue and names — `audio/kinds.ts` (114), `audio/catalog.ts` (279) — PURE
- `kinds.ts`: every sound name, grouped as the Rust crate makes them: `WATER` 11 (`:14`), `THINGS` 34 (`:19`),
  `HOME_THINGS` 14 (`:24`), `EVENT_THINGS` 8 (`:28`), `OUTDOORS` 4 (`:36`), `MUSIC` 3 (`:40`), `MONO` 7 (`:47`),
  `BLIPS` 21 (`:52`), 5 surfaces × 2 footwear × 4 versions (`:56-60`), 5 bird species with pitch/level/bout/pause/rest
  /turn-taking (`SPECIES :77-83`, 3 versions each), room sizes. Rust tests check each name is one it makes.
- `catalog.ts`: playback level per loop and drift (speed wander) (`LOOPS :38`), music level 0.235 (`:31`), playlist
  (dance while dancing, slow 20:00–06:00, folk by day: `pieceAt :101-108`), one-shot levels (`ONCE_LEVEL :110`),
  ambience levels (`AMBIENCE :117`), footstep levels/crowd/voices/timing (`STEPS :127`), event limits (`EVENTS :149`:
  ≤3 doors per 0.6 s, ≥0.15 s apart, none past 0.35 distance gain or above speed 2), street/weather (`OUTSIDE :166`),
  UI bus 0.5 (`EFFECTS_LEVEL :173`), LUFS guard bands per group (`GUARD :186`: things -35..-20, steps -48..-38,
  ambience -40..-32, UI -45..-28), `everySound()` (`:230`) list for tools/tests.
- Tests: `web/tests/sounds.test.ts` (loudness reference tones, every sound inside its guard band as heard),
  `web/tests/music.test.ts` (playlist). Tool: `tools/audio/listen.ts` (`bun run sounds`: WAVs + LUFS/centroid index,
  `--against` diff).
- Rust: tables become `const` data next to `crates/sound` (the names are already Rust `&str` lists there:
  `things::THINGS`, `water::WATER`, …). Ideally the names become an enum shared by content parsing and the mixer.

### 1.5 World sound director — `audio/world.ts` (1018) — mixed PURE + BROWSER + RENDER
Ticks every 100 ms off drawn frames (`TICK_MS :56`); a 1 s watchdog fades everything out if no frame for 2 s
(`STALE_MS :58`, `:264`, `hush :595`). Presentation only: reads the snapshot (`FrameState`), never writes the sim.
- **Loops of things in use** (`WorldSound.update :328`): for each resident drawn on the lot in view, the sound of what
  they do: content `sound`/`sounds` on the object/interaction, else the animation tag (`ACTION_SOUNDS :65`: cook→sizzle,
  chop, shower, bath→bathFill then bathSoak after 7 s `BATH_FILL :62`, wash→tap, watch→tv, music/listen/dance→music,
  bake→ovenFan, typing, watering, pruning…), eating by what is on the plate (`eatenWithFork` → cutlery), `none`
  silences (`soundOf :98`, `endSoundOf :117`). One loop per kind, louder with more users (users joined with average
  pan and room-size shares, `join :185`, `:1001`), placed via `Placed`, starts at a random offset in the buffer
  (`placedLoop :631`), playback-rate drift (`:507-511`), fades 0.4 s (`FADE :60`), crossfade on a kind change
  (`:491`).
- **Ambient things** (content `ambient`; `runs.sound` for a machine running alone; `ambientWhile`: a hood only while
  the hob under it sounds), on the lot in view only (`setWorld :275`).
- **One-shots**: use start (`sound` in `ONCE_*`), use end (`endSound`: flush, kettleOff, till…), knock at the door
  (re-knock timers), letterbox when its `open` turns true, curtains drawn/opened (`curtains :318`, ≤2 nearest a
  change), doors/gates from `renderer.doorSounds()` (`:337`; `doorClose` started 0.18 s in to meet the drawn leaf
  shutting, `DOOR_SHUT_AT :202`; rate 0.94–1.06 random; limited by `doorMay`), pre-made before they are wanted
  (`:199`). `happen :529`.
- **Ambience**: outdoor bed (night 0.05 / day 0.03), crickets at night, mono buffers made on the page once per rate
  (`:1006-1018`).
- **Birds** (`class Birds :848`): 5 unseen flock birds with fixed pans, 3 dawn-only (`FLOCK :788`); birds the renderer
  draws (`renderer.birds()`, `:946`) sing when within 45 m and on screen (`HEARD_RANGE :802`), level by distance;
  bouts/pauses/rests per species scaled by time-of-day activity (`birdActivity` shared with the renderer, so seen and
  heard peak together, `render/types.ts:34`), turn-taking (wait for a quiet moment, sometimes answer), up to 3 at once
  at dawn; each bird's song made from its own seed/pitch/pace/nearness in the worker, retry after 250 ms if not yet
  made (`:804`); tells the renderer it sings (`renderer.birdSings(id, dur)` `:913`, beak animation).
- **Outside** (`Outside`, §1.7) and **footsteps** (`Footsteps`, §1.6) are driven from here.
- Placement: pan from `renderer.project(x, y, z)` → screen x (`inPicture :582`, `panAt :626`, `screenPan :834`);
  storeys not shown are silent (`shown :568`); `acoustics.look` from the camera target/radius.
- Debug/test hooks: `playing()` (`:324`) → `window.__bench.sound()`; `__bench.soundOf(object, use, anim, recipe)`
  (`game/session.ts:2486-2496`). Tests: `web/tests/worldSoundOf.test.ts` (5), `web/tests/birds.test.ts` (4, partly
  renderer), `web/tests/events.test.ts` (12).
- Renderer API used: `project`, `simHead`, `simStride`, `doorSounds`, `gust`, `birds`, `birdSings`; game state used:
  `game.speed`, `game.townOpen`, `game.storey`, `game.mode`, `game.minute`, `game.objects` (via `ui/state.svelte`).
- Rust: ~70 % is PURE decision logic over the snapshot (port 1:1). The BROWSER part is node creation/fades; in Rust it
  becomes commands to the audio-thread mixer (`play(buffer, place, level, rate, offset)`, `set_target(voice, param,
  value, τ)`, `stop`). `Math.random()` calls (offsets, drift, door rates) need a seeded RNG (fine: presentation only).

### 1.6 Footsteps — `audio/footsteps.ts` (191), `audio/surfaces.ts` (113) — PURE + BROWSER + RENDER
- Player: each resident in view walking/jogging/running is heard putting each heel down, on wood/tile/carpet/grass/
  paving, in shoes or barefoot (barefoot when drawn without shoes: asleep, to the bath).
- How: renderer gives stride phase and rate (`renderer.simStride`, left heel at 0, right at 0.5). Looks 10×/s and
  schedules every heel strike due before the next look at the exact audio time the foot lands, using
  `AudioContext.getOutputTimestamp()` to map the frame clock onto the audio clock minus output latency
  (`footsteps.ts:7-11`, `:113`). `nextStrike :38`, `stepDue :51` (one step per strike, never two of one walker closer
  than `STEPS.apart`). Few voices at once, `perLook` cap, level ÷ √walkers (`crowd`), none beyond ~68 m
  (`farthest`), jog/run add level (`gear`). Rate ±2 % per foot ×0.95–1.05 random (`:163`). Buffers per
  (surface, wear, version) made on first use (<1 ms each, `:173`).
- Surface (`surfaces.ts`, PURE): floor covering finish → surface (`FINISH :18`, 17 finishes), else the room's floor by
  furniture (bath/kitchen tile, bedroom carpet, else wood: `roomFloor :39`, shares `render/shared/house`
  `ROOM_FURNITURE`), upper-storey outdoor = deck (wood), roads/pavements (`render/shared/roads` `roadTiles`,
  `townRoads`) and paths = paving, else grass (`Ground.at :69`). Cached per world.
- Tests: `web/tests/footsteps.test.ts` (6: levels, strike timing at walk/run).
- Rust: logic 1:1. Needs the audio clock ↔ frame clock mapping inside the Rust mixer (the worklet's
  `currentFrame` + a latency estimate; `getOutputTimestamp` is main-thread only: keep reading it via web-sys and post
  the offset to the mixer).

### 1.7 Street and weather — `audio/outside.ts` (291) — PURE rules + BROWSER
- Player: cars driving near where the camera looks (households' cars and the work taxi), engine + tyre loops pitched
  and levelled by on-screen speed, nearest 3 (`OUTSIDE.car.voices`); a car door shut / parked car setting off near
  the middle (`carEvents`, ≤2 a look); the town bed fading in as the camera zooms out to the town view (60 % at
  night); leaves/grass wind following the gust the grass shader shows (`renderer.gust(x, z)`, `:132`), lower indoors
  and from high up.
- Rules (PURE): `nearness :30`, `carSound :39` (idle at lights 0.35, full at 30 m/s screen speed; the traffic clock is
  4× real), `townLevel :46`, `leavesLevel :55`. Car speed smoothed from row positions between looks (`:85-94`);
  playbackRate eased τ 0.25 s (`:228`). Pan from `renderer.project` and `window.innerWidth` (`:237`).
- Tests: `web/tests/outside.test.ts` (4).
- Rust: 1:1; `window.innerWidth` → the Rust renderer's viewport.

### 1.8 Event rules — `audio/events.ts` (51) — PURE
`doorMay :11` (sliding window of door times), `carEvents :27` (door bit cleared = shut; parked→driving = start; taxis
excluded), `changed :33` (set diff for curtains), `useSounds :47` (self-serve: only the self-serve's `endSound`).
Tests: `web/tests/events.test.ts`. Port 1:1.

### 1.9 Tools-only maths — `audio/loudness.ts` (83), `audio/offline.ts` (117) — PURE
- `loudness.ts`: ITU-R BS.1770-4 LUFS with K-weighting at any rate (libebur128 formulas, exact standard coefficients at
  48 kHz, `:31-53`), gated blocks (`:62-83`). `offline.ts`: radix-2 FFT (`:14`), FFT convolution with loop wrap
  (`:56`), `spaced()` = the `space.ts` graph applied to samples (`:95`), checked against Chromium's rendering.
- Used by `web/tests/sounds.test.ts`, `web/tests/space.test.ts`, `tools/audio/listen.ts`. Not shipped in game logic.
- Rust: move into `crates/sound` (dev/test side) as `cargo test`; the convolver/FFT here doubles as the reference for
  the real-time convolver.

### 1.10 Interface blips — `ui/sfx.ts` (49, consumer) — BROWSER
`play(sound)`: 21 blips, debounce 45 ms, longer gaps for money (1.5 s) and notifications (4 s), shared clocks
(`:15-20`); buffer per rate made on first play; start at `currentTime + 5 ms` on the effects bus (`:26-49`). Off with
the "Sound effects" setting. Port 1:1 onto the Rust mixer.

### 1.11 Misc — `audio/random.ts` (10): xorshift32 for repeatable choices. PURE.

---

## 2. `crates/sound` + `crates/sound-wasm` — Rust already

- What: every sound synthesised, no files (`crates/sound/src/lib.rs:1-9`). Modules: `water` (741: pink-noise jets +
  van den Doel bubbles; shower, tap, washUp, bath, washer, dryer, dishwasher, fountain, flush), `things/` (machines
  768, games 672, once 664, crafts 643, home 812, events 320, synth 324 building blocks), `outdoors` (261: car engine
  55 Hz harmonics + exhaust, tyres ~1 kHz hiss, town, leaves), `music` (992: seeded composer, 3 pieces ~30 s, Folk 100
  bpm G, Dance 120 bpm Am, Slow waltz 72 bpm F; Karplus-Strong plucks, band-limited saws, drums, looped with tails
  wrapped), `mono` (457: sizzle, chop, TV, drums, bed, crickets, knock — some bit-matched to the old Web Audio
  graphs), `birdsong` (323), `blips` (330, browser band-limited oscillator shapes), `steps` (444), `rooms` (198: IRs,
  early reflections + dense tail, highs die first, nothing < ~200 Hz, energy 1), `dsp` (876 + `dsp/` 482:
  `node_filter` = Web Audio biquad maths, pink noise, seeded RNG, `Osc` rotation sine, `Decay`, `Modal`, `Pluck`,
  `saw`, loop-seam folding, `set_level`).
- Determinism: f64 maths, f32 buffers, JS rounding (`js_round`), `libm` (fdlibm) so native = wasm = old TS: 201/203
  sounds bit-exact vs the old TS at port time (`rust-port` note). Only dependency: `libm` (`crates/sound/Cargo.toml`).
- Bindings (`crates/sound-wasm/src/lib.rs`): `make`, `mono`, `blip`, `step`, `song`, `room`, `lowpass`; `Sound` with
  `takeLeft/takeRight` (moves, no copy); panic hook to `console.error`; refuses to build without `simd128`
  (`:6-9`).
- Perf: software `libm` sin/exp dominated; tones turned by rotation (one sin/cos per note, `dsp/tones.rs`); whole set
  ~4.7 s at 48 kHz in wasm, music ~1.75 s before the rewrite then 10× faster.
- Tests: 36 `#[test]` in `crates/sound` (every sound whole/finite at 16–96 kHz, loop seams, levels), 1 in
  `sound-wasm`; `tools/audio/listen.ts` renders.
- Pure-Rust client: link `sound` directly; delete `sound-wasm` + `audio/wasm-pkg/`. Nothing hard.

---

## 3. Voice (`voice/`, `crates/voice`, `crates/voice-wasm`)

### 3.1 Voice director — `voice/index.ts` (789) — PURE decisions + BROWSER + RENDER
- Player: residents speak aloud with lip-sync and optional subtitles; only the inspected resident and whoever they
  talk to, and both sides of a conversation the player ordered (`:6-8`); babies silent. Lines hand-written
  (`lines.ts`) or written by the LLM (`talk/`, setting `voiceWriter`).
- Triggers (`VoiceDirector.update :239`, every 100 ms): social interaction start/good/bad, starting to use something
  (60 % chance, `ACTION_CHANCE :79`), new emotion (50 %), planner thoughts (6 s quiet gap), calling a name. Line made
  **ahead** while the resident walks to the object (dice rolled at plan time, clip cached, dropped after 60 s:
  `AHEAD_MS :52`, `:440-487`) so it plays on arrival.
- Limits: ≤2 voices at once, ≤2 lines in flight, ≤2 being written (`:43-50`); a line not ready in 4 s (6 s for LLM
  lines) is dropped (`:46-48`); answers wait ≤15 s for the other side (`:71`).
- Self-protection: 3 late lines in a row, or >10 % frames over 50 ms while speech is being made (and over twice the
  idle share), or the sim falling below 90 % rate in >30 % of seconds while making speech → Auto steps the voice to the
  CPU, else voices pause for the session (`:53-69`, `BusyShare` §3.9, `:372`). Frames within 500 ms after a game hold
  are not counted (`HELD_GRACE_MS :60`).
- `say` (`:603-677`): text split into pieces (`speechPieces`), each piece synthesised after the previous (streaming:
  playback starts when piece 1 is ready, next made while one plays), played via `playClip` at the speaker's place
  (`placeFor :724`: pan from `renderer.project`, room reverb, wall muffle), `renderer.setSpeech(row, visemes,
  startTime)` for the mouth, subtitles shown for clip length + 1.2 s.
- Walk-mode chat: `answer(id, from, words, before, signal)` (`:218`) → `LlmWriter.answer`, spoken too
  (`game/session.ts:695`).
- Debug: `?debug` → `window.__voices` (`:184`: `heard` last 50 lines, `writer.log`); `stats()` (`:333`) → F3 thread
  overlay (`debug/threads.ts`).
- Tests: `web/tests/voiceBusyShare.test.ts` (2) only; the director itself has no unit tests (covered by
  `tools/voice/check.mjs` partially and in-game play).
- Rust: decisions 1:1; async promise chains become a small state machine per line (pieces, in-flight counters,
  deadlines). Depends on `game` UI state (`roster`, `inspected`, `households`, `relationships`, `speed`).

### 3.2 Lines — `voice/lines.ts` (199), `voice/writer.ts` (48) — PURE (+ fetch)
- `content/voice/<lang>.json` + content-pack overlays (`Content.voice`), keyed by social id + phase, object/interaction,
  interaction id, anim tag, emotion, thought kind (`THOUGHTS :47`). Most-specific-first lookup (`use :94`), picked by
  hash (never the sim RNG, so voices cannot change the game), not repeating the last 3 per resident/key (`RECENT :56`,
  cap 4096 keys). `fill` `{name}`/`{me}` (`:178`), `speechPieces` (`:183`: sentences, ≥20 chars per piece).
  `scripted()` (`writer.ts:34`) maps a `LineRequest` to a hand-written line.
- Rust: 1:1 (serde for the JSON).

### 3.3 Voices — `voice/voices.ts` (210) — PURE
10 Supertonic presets F1–F5/M1–M5 with our names and median f0 (`PRESETS :31`); `voiceFor(id, gender, stage, choice)`
(`:152`) derives style + pitch/depth/speed from a hash of the id (stable forever), teens raised, children = a higher
woman's voice raised to 245–290 Hz and made smaller; creator choice factors within `VOICE_RANGE` (±12 % pitch/speed,
±8 % depth, `:97`) and hard limits (`:99-101`); saves store the preset name (`game/household.ts:6,146`); legacy Pocket
TTS / Kitten fields ignored. `withTone` (`:194`) per-line tone. Used by `ui/screens/CreateHousehold.svelte`,
`SettingsPanel.svelte`. Port 1:1 (save compatibility: keep names and factor semantics).

### 3.4 Voice service — `voice/service.svelte.ts` (509) — SVELTE + BROWSER
- One TTS worker app-wide; `voiceStatus` `$state` (`:70`: state, device, progress) for settings/creator.
- `ensureVoice(device?)` (`:175`): Auto = GPU if WebGPU adapter, else CPU; `stepDownVoice` (`:498`) GPU→CPU on a slow
  machine; restart on wasm trap / device lost up to 3× (`MAX_RESTARTS :114`); pause/resume per game session.
- Clip cache: LRU 24 MiB keyed by language, `MODEL_ID`, voice, text (`:217-275`) — valid because inference is
  deterministic (seeded noise). In-flight dedupe (`speak :244`).
- Every synth takes an `inferenceSlot` (§5.4) so TTS and LLM never share the GPU at once (`:277-295`).
- "Test this computer" (`runBenchmark :371`): 3 lines while the scene draws; verdict good/ok/slow (`benchVerdict
  :361`: a 2 s line within ~1.5 s, smooth frames); stored in `localStorage['littlelives.voiceBench']` per `MODEL_ID`
  (`:66-68`, `'supertonic-3@3cadd1e+nb8w+6steps/ort-web@1.31.1'`).
- Started after boot via `whenModelsMayStart` (`autoStart :443`); an `$effect` follows `settings.voices` / device
  choice (`:454-492`).
- Rust: the state becomes a plain struct the Rust UI reads; the LRU cache is trivial; the `MODEL_ID` changes with the
  new runtime (invalidates stored benches and clip-cache keys: fine).

### 3.5 TTS worker — `voice/tts.worker.ts` (194) — BROWSER (Worker, Cache API, WebGPU, ORT)
- Loads ORT wasm (shared cache), voice wasm, 4 graphs + `tts.json` + `unicode_indexer.json` + `en-us.lexz` + 10 style
  JSONs (~291 KB each), all SHA-256 pinned (`:45-72`), cache `littlelives-voice-v7` (`:31-33`), drops old Pocket TTS
  caches (`:132`).
- Sessions created one at a time; on GPU `text_encoder` and `vector_estimator` outputs stay as GPU buffers
  (`preferredOutputLocation: 'gpu-buffer'`, `:168-170`); per-line constant inputs (style, masks, step numbers)
  uploaded once per line via `Engine.upload` (`:180-187`, buffers padded to 16 bytes or WebGPU errors). Lines queued
  one at a time (`:80`).
- Errors: a `WebAssembly.RuntimeError` (ours or ORT's) marks the worker dead → main thread starts a new one
  (`:119-128`); `device.lost` → restart (`:192`). Panic text from our wasm via `globalThis.__wasmPanic`
  (`:84-87`, `crates/voice-wasm/src/lib.rs:16-35`).
- `measure` → `ml/gpuMemory.ts` counts GPU buffers (`:92`, `:103-106`).

### 3.6 Supertonic pipeline — `voice/supertonic.ts` (230) — PURE orchestration over ORT
Per line (`synthesizeLine :150`):
1. `voice-wasm` `Voice.line(text, pitch, depth)` → plain text + Misaki phonemes (`:152`).
2. `prepareText` (`:102`): NFKD, emoji strip, quote/dash normalising, final punctuation, wrapped `<en>…</en>`.
3. Text ids: Unicode code point → id via `unicode_indexer.json` (`:161-165`), int64 [1, n].
4. `duration_predictor(text_ids, style_dp, text_mask)` → seconds / (1.05 × voice speed) (`:178-183`; one float read
   back).
5. `text_encoder(text_ids, style_ttl, text_mask)` → `text_emb` (kept on GPU).
6. Latent = deterministic N(0,1) noise [1, 144, frames] (latent_dim 24 × compress 6; frames =
   ceil(floor(sec·44100) / (512 × 6)), `:187-191`), seeded by FNV-1a of `style|speed|text` (`hashString :115`, hashed uniform
   `uniform :122`, Box–Muller `noise :131`).
7. `STEPS = 6` flow-matching passes of `vector_estimator(noisy_latent, text_emb, style_ttl, latent_mask, text_mask,
   current_step, total_step)` (`:87`, `:198-213`; 6 ≈ reference 8 at spectral corr 0.97+, 25 % faster; 4 = 2× faster
   but rough). Latent stays on GPU between passes.
8. `vocoder(latent)` → 44.1 kHz wav (`:215`).
9. `Line.finish(wav, 44100)` (Rust): resample to 24 kHz, trim, PSOLA pitch/size, level; `Line.visemes()` flat track.
- Measured (GPU): ~21× → 25–27× real time after 8-bit MatMulNBits (`ml-opt-run`); text encoder 2.4 → 1.4–1.5 ms per
  second of speech after GPU-resident inputs; GPU buffers 396 → 131 MB loaded (peak 587 → 345 MB), worker memory 878
  → ~221 MB. CPU (wasm EP, 2 threads): ~2.1–2.5× real time (`tts.worker.ts:5`), 3.7× at 4 threads
  (`model-replacement` note). Device test: 0.5 s from asking to hearing on M3 Pro GPU (`talk/devices.svelte.ts:19-21`).
- Checks: `tools/voice/check.mjs` (Bun, ORT CPU 4 threads): bit-identical across sessions, golden hashes, every style
  speaks + median pitch, pitch/speed/depth controls, dictionary covers all lines (`tools/voice/check.mjs:1-17`).
  `tools/voice/bench.mjs` + `voice/bench.ts` + `voice-bench.html`: per-part timings, GPU bytes, worker memory, WAVs,
  `--compare A B` (spectral corr, LSD).

### 3.7 Player — `voice/player.ts` (74) — BROWSER
`playClip(samples, place)` (`:29`): 24 kHz mono buffer → `Placed` on the voices space (pan, room, wall; **no distance
falloff** for voices) → voices bus; `voiceSpeaking(true/false)` around it (ducking); `startTime` = `performance.now()`
+ output latency (for lip-sync), `setPlace` to follow a walking speaker, `stop`, `ended`; hidden tab stops all clips
(`:22-26`). Used by director, settings preview, creator.

### 3.8 Visemes — `voice/visemes.ts` (35) — PURE
15 Oculus visemes (`VISEMES :7`), energy at 100 Hz, flat layout `[n, e, times(n+1), visemes(n), energy(e)]`
(`parseVisemes :25`). Consumed by `render/shared/characters/face.ts:12`, `render/pc/PlayCanvasRenderer.ts:120`,
`debug/characters.ts:51`. In Rust pass `VisemeTrack` as a struct; no flattening needed.

### 3.9 BusyShare — `voice/busyShare.ts` (41) — PURE
Windowed "is speech making frames/sim worse" judge (`add :23`: busy share > threshold and > 2× idle share). Test
`web/tests/voiceBusyShare.test.ts`.

### 3.10 `crates/voice` (3.1k incl. tests) + `crates/voice-wasm` (100) — Rust already
- `g2p.rs` (721): English → Misaki phonemes, port of Misaki `en.py` rules without POS tagger or espeak-ng;
  `[word](/phonemes/)` overrides; `lexicon.rs` (Misaki gold+silver merged, `en-us.lexz` 1.3 MB gz); `numbers.rs`
  (cardinals, ordinals, years, decimals); `rules.rs` (letter-to-sound guesses for names).
- `dsp.rs` (564): TD-PSOLA pitch/size with autocorrelation pitch analysis (40 ms windows / 10 ms hop, 50–500 Hz), trim,
  level; `resample.rs` (163): Kaiser-windowed sinc, 16 zero crossings, β 8 (~-80 dB), f64 throughout.
- `visemes.rs` (422): phonemes → visemes with durations spread over voiced span, pauses snapped to real gaps, 100 Hz
  energy.
- `LineInputs::finish` (`crates/voice/src/lib.rs:71`): resample → trim → shape → visemes → level (last).
- Tests: 38 (`tests/g2p.rs`, `tests/visemes.rs`, `tests/lines.rs`: every hand-written line's words in the dictionary).
- Bindings (`crates/voice-wasm/src/lib.rs`): `Voice::new(lexicon)`, `line(text, pitch, depth)`, `Line.text/finish/
  visemes`, `unknownWords`, `median_pitch` (creator + checks).
- Pure-Rust client: link directly; only the model inference in between is missing.

---

## 4. LLM (`llm/`)

### 4.1 Model spec — `llm/models.ts` (70) — PURE
LFM2.5-350M (Liquid AI, LFM Open License v1.0, commercial use only under $10M revenue), onnx-community 4-bit export
repacked by `crates/tools/src/llmslim.rs` (tied embedding stored once −33.6 MB, rotary tables cut 128k → 4096 positions
−32.8 MB: 293.6 → 228.4 MB, gz 195.4 MB). Files: `tokenizer.json` 3.3 MB, `tokenizer_config.json`, `model_q4.onnx`
183 KB, `model_q4.onnx_dataz` 195.5 MB (`:54-57`), `positions: 4096` (`:59`), ChatML with `<|startoftext|>` BOS, stops
`<|im_end|>`, `<|endoftext|>`; defaults maxTokens 32, T 0.7, top-k 40, top-p 0.9, repetition penalty 1.15, stop at
newline (`:46`).

### 4.2 Chat format — `llm/chat.ts` (47) — PURE
`formatChat` (`:36`) builds ChatML in **parts** so the KV/conv state after each part is cached: [BOS + system + worked
examples] (same for everyone) / [persona `lead`] (same per speaker) / [the moment + `<|im_start|>assistant\n` + reply
prefix like `Mia: "`].

### 4.3 Generation loop — `llm/generate.ts` (516) — PURE over a session interface
- State discovered from the graph: every `past_*` input fed from the `present*` output of the same name
  (`presentName :214`; LFM2 hybrid: `past_conv.N` conv states + `past_key_values.N.key/value`), empty state = zero-length
  sequences / zeroed fixed states, fp16 or fp32 (`emptyState :219`).
- `PrefixCache` (`:111`): LRU of 8 states keyed by prompt text up to each part; held tensors never disposed while held.
  Effect: the worked examples are read once per session, a persona once per resident, a line only reads the moment.
- `step` (`:241`): input_ids, attention_mask, `num_logits_to_keep=1`, position_ids; logits read back (GPU → CPU wait;
  fp16 → fp32 `halfToFloat :283`).
- Positions: prompt ≥ 4096 refused, reply capped at what is left (`:310-311`; test `web/tests/llmPositions.test.ts`).
- Sampling (`sample :448`): repetition penalty, greedy at T 0, else top-k via min-heap, stable sort (ties by id), softmax
  at T, top-p cut, seeded `mulberry32` (`game/noise`). Constraints: `avoidStart` bars the first token of example lines
  (no copying), `stopAt` strings (closing quote), `stopAtNewline`, `sentences` = exact sentence count — until met, a
  precomputed set of non-plain tokens (specials, quotes, newlines, emoji, other scripts) is barred, and
  "sentence-end+quote" tokens are rewritten to the bare punctuation token (`plainTokens :191`, one pass over 64k vocab
  ≈ 70 ms once). `nonFinite` flag for broken runtimes.
- Timing breakdown `steps.run/read/pick` (`:99`): on GPU, read ≈ 1.9 ms/token of which ~1.45 ms waiting for the GPU,
  ~0.45 ms copy (`ml-opt-run`).
- Measured: GPU decode 187 tok/s (2026-11-05), 205 tok/s warm (2026-11-12), ~160 in device tests; warm load 1.1 s,
  five test lines 241 ms, cached prefill 31 ms; CPU 4-bit MatMulNBits 2.4 tok/s (8–16 s a line: "every token unpacks
  all the weights"), upstream 8-bit 1.4 tok/s, plain int8 MatMulInteger 20–35 tok/s but ~590 MB (`llm-device-switch`).
  Firefox 158 WebGPU 9.7 tok/s, Safari 114 (`talk/devices.svelte.ts:158-164`). GPU top-k via a second ORT session was
  slower (bitonic sort ~136 dispatches): rejected.
- Check: `tools/llm/check.mjs` (Bun, CPU, 4 threads): prompt token budgets, part caching equals no caching, greedy
  golden text, sentence counts 1–5, seed variety. Bench: `tools/llm/bench.mjs` + `llm/bench.ts` + `llm-bench.html`.

### 4.4 CPU graph patch — `llm/cpuGraph.ts` (200) — PURE (protobuf surgery)
ORT-web's WebGPU build has no CPU kernel for `GatherBlockQuantized`; `forCpu` (`:142`) rewrites that one node into
Gather + unpack nibbles + scale on the protobuf wire format (`:1-13`). Test `web/tests/llmCpuGraph.test.ts` (same rows
as the original op, with/without zero points). Disappears with our own runtime.

### 4.5 Worker and service — `llm/llm.worker.ts` (115), `llm/service.svelte.ts` (225), `llm/protocol.ts` (27)
- Worker (BROWSER): cache `littlelives-llm-v2`, files SHA-256 pinned, `Tokenizer` from `@huggingface/tokenizers`
  (`:90`), session with external data and `preferredOutputLocation: 'gpu-buffer'` (state stays on GPU, only logits come
  back, `:93-98`), replies queued one at a time; each has a `deadline` (`Date.now()`), skipped if passed before
  start, cut short (keeping finished sentences, `stop: 'deadline'`) if passed during (`:55-73`); `abort` by id;
  device lost → restart.
- Service (SVELTE): `llmStatus` `$state` (`:28`), `ensureLlm(device)` (`:122`, waits `whenModelsMayStart`, restarts on
  another device), `generateText(messages, params, {reply, lead}, deadline, signal)` (`:159`, each in an
  `inferenceSlot`), `llmStats` for F3 overlay (tokens/s, prefill ms, cached share, busy share), restarts ≤3 on device
  loss (test `web/tests/llmRestart.test.ts`).

### 4.6 Tokenizer facts (from the shipped `tokenizer.json`)
Byte-level BPE, 64,400 vocab, 63,683 merges, 509 added tokens, no normaliser, no byte fallback. Pre-tokenizer: Split on
a GPT-4-style regex with a lookahead `\s+(?!\S)` (needs `fancy-regex`, or a hand-written scanner), then ByteLevel
(no prefix space); decoder ByteLevel. Only `encode(text, no specials)`, `decode(ids, skip specials)`,
`token_to_id` are used (`generate.ts:44-47`, `llm.worker.ts:102`).

---

## 5. ML infrastructure (`ml/`)

### 5.1 `ml/ort.ts` (76) — BROWSER
`importOrt` = `onnxruntime-web/webgpu`; `hasWebGpu` (adapter probe, yes remembered, no re-asked, `:25`); `cpuThreads`
= min(2, cores − 3) so speech never takes the page/sim/compositor threads (`:44`); `configureOrt` (1 thread on GPU, no
proxy worker, our own downloaded wasm, `powerPreference: 'high-performance'`, `:53-61`); `sessionOptions` (graph opt
'all', `preferredOutputLocation`, `:69`).

### 5.2 `ml/assets.ts` (154) — BROWSER (Cache API, fetch, DecompressionStream, SubtleCrypto)
Per-worker versioned caches (`openCache :8`, old versions deleted), one shared runtime cache `littlelives-ort-v1`
(`:20-28`), `fetchFiles` with byte progress (`:68`), per-worker dedupe (`fetchOnce :92`), `forget` once a session has
its own copy (memory), gzipped files named `*z` (not `.gz`, so servers don't set Content-Encoding, `packed :46`),
`gunzip` (`:51`), SHA-256 of the unpacked bytes checked on download, mismatches never cached (`fetchCached :116`;
test in `web/tests/talkClean.test.ts` "fetchCached"). In Rust: `sha2` (memory notes sha2 0.11 held back), gunzip via
`DecompressionStream` through web-sys (native speed) or `miniz_oxide`; Cache API via web-sys.

### 5.3 `ml/gpuMemory.ts` (46) — BROWSER, bench-only
Monkey-patches `GPUDevice.createBuffer` / `GPUBuffer.destroy` to count live/peak bytes. In Rust: count in our own
allocator wrapper around `wgpu::Device::create_buffer` (exact, no patching).

### 5.4 `ml/schedule.svelte.ts` (166) — PURE-ish (SVELTE state)
- Models load only after the page booted and in the first idle moment (`startModelsAfter :156`, `whenModelsMayStart
  :138`); `holdInference(reason)` (`:63`) / `holdInferenceWhile` (`:81`) from `game/session.ts:47` while a game loads
  or a focus switch rebuilds the scene (forgotten holds end after 120 s, `HOLD_MAX_MS :20`); `heldSince` lets the
  director ignore lateness caused by holds.
- `inferenceSlot(device, signal)` (`:100`): **one GPU job at a time across TTS and LLM** (each has its own WebGPU device
  in its own worker today, so this is the only arbitration); CPU jobs only wait for holds. Test
  `web/tests/inferenceSchedule.test.ts` (6).
- Rust: same queue; if both models share one wgpu device with the renderer (see §8.3), this becomes a GPU time budget
  per frame instead.

---

## 6. Talk (`talk/`) — the game's side of the LLM

### 6.1 `talk/writer.ts` (139) — PURE over `generateText`
`LlmWriter.write(req, frame, signal)` (`:80`): moment → prompt → reply within `WRITE_MS = 3500` (`:18`) → `cleanLine`;
cut short keeps finished sentences. Sentence count by seed: 1–5 at 20/25/25/15/15 % (`LENGTHS :26`); 160 tokens max
(`LINE_TOKENS :22`), stop at closing quote (`LINE_STOPS :24`); 2 hand-written lines as tone examples whose first
tokens are barred (`EXAMPLES :40`). `prime` (`:70`) reads a persona ahead (≤30 s) when a resident is picked, because on
one thread persona + examples take seconds. `answer` (`:106`): walk-mode chat, 20 s budget (`ANSWER_MS :20`). `?debug`
log (`window.__voices.writer.log`, ≤30 entries).

### 6.2 `talk/prompt.ts` (193), `talk/context.ts` (235), `talk/text.ts` (23) — PURE (+ fetch)
- `prompt.ts`: `TalkText` (`content/talk/<lang>.json` + packs, `text.ts:12`) → three-part messages (`buildMessages
  :163`): rules + worked examples (fictional residents), persona (`personaText :105`: life stage/gender phrase, job,
  traits/perks), situation (`situationMessage :140`: when "Tuesday evening" `whenText :189`, where, feelings, low needs,
  thoughts/wishes, nearby things, who and relation, the event `eventText :115`, example lines, sentence count).
- `context.ts`: `gatherMoment` (`:47`) reads `game` UI state (`roster`, `households`, `relationships`, `rooms`,
  `sims`, `objects`, `weekday`, `minute`), content and the snapshot; nearby = within 3.5 tiles same storey, ≤3
  (`:22-23`); needs < 0.3 mentioned (`:25`); place/room/relation helpers. `firstName` also used by
  `ui/WalkView.svelte:3`.

### 6.3 `talk/clean.ts` (83) — PURE, safety-critical
`cleanLine(raw, {me, names, blocklist, max, cut})` (`:31`): strips labels ("Mia's line:"), quotes, stage directions,
narration ("Mia smiles", "She says": verb list `:29`), non-plain characters (`ALLOWED :27`), ≤5 sentences
(`MAX_SENTENCES :24`), blocklist words reject, unfinished last sentence dropped when cut. "Nothing is ever spoken or
shown that didn't pass here" (`:5`). Test `web/tests/talkClean.test.ts`. Port 1:1 with the same regexes (`regex`
crate supports these classes; no lookarounds used here).

### 6.4 `talk/devices.svelte.ts` (419), `talk/talk.svelte.ts` (67), `talk/index.ts` (41) — SVELTE + BROWSER
- Device test (`runDeviceTest :254`): load model on the device, write 5 lines (1–5 sentences, greedy), speak each piece
  by piece as the game does, measure load, prefill (cold/cached), tok/s, write time, first-piece speech, ask→audio,
  speech RTF (must be < 1, `MAX_RTF :97`), frame median/p95 vs idle; correctness = finite logits, lines pass
  `cleanLine`, finite samples. Verdict: LLM lines used if right + smooth + in time (line within 3.5 s), voices off if
  even speech alone > 3 s (`SPEECH_MS :95`). Stored per LLM version, voice model, GPU name, device in
  `localStorage['littlelives.deviceTests.5']` (`:89`), older keys dropped. `llmDevice()` (`:141`): Auto = GPU unless
  none/wanting, then CPU (which today always fails the test → hand-written lines). `browserHint` for Firefox (`:165`).
- `talk.svelte.ts`: `$effect.root` follows settings: auto-run the test once per GPU, load/unload the LLM, switch device.
- `talk/index.ts`: `sampleLine()` for Settings "Write a sample line"; `?debug` → `window.__llmBench` (device test,
  driven by `tools/llm/devices.mjs`).

---

## 7. Model graphs: ops to implement (counted from the shipped files)

| Graph | Nodes | Heavy ops | Everything else |
|---|---|---|---|
| LFM2.5 `model_q4.onnx` | 377 | `MatMulNBits` 4-bit ×93, `GroupQueryAttention` ×6 (com.microsoft), `Conv` ×10 (short causal conv blocks), `GatherBlockQuantized` ×1 (4-bit embedding) | SimplifiedLayerNorm ×44 (RMSNorm), SkipSimplifiedLayerNorm, Mul, Add, Sigmoid (SiLU/gates), Reshape/Slice/Split/Concat/Transpose, Cast, Gather, Neg |
| Supertonic `duration_predictor` (fp16 weights, 1.6 MB gz) | 1113 | Conv ×31, MatMul ×8, Gemm ×2, Softmax ×2 | LayerNorm, Erf (GELU), Pad, PRelu, Relu, Clip, Where, Exp, Pow; 470 Constant + shape plumbing |
| `text_encoder` (9.1 MB gz) | 2112 | `MatMulNBits` 8-bit ×44, MatMul ×20, Conv ×6, Softmax ×6 (attention) | LayerNorm ×15, Erf, Tanh, Pad, Split, Tile; ~1,500 shape/constant nodes |
| `vector_estimator` (63.7 MB gz, run 6× a line) | 1364 | `MatMulNBits` 8-bit ×94, MatMul ×16, Conv ×28, Softmax ×8, Gemm ×2 | LayerNorm ×36, Erf ×28, Sin/Cos (step embedding), Softplus, Tanh, ReduceSum, Reciprocal; 237 Transpose |
| `vocoder` (24.8 MB gz) | 519 | `MatMulNBits` 8-bit ×21, Conv ×12 | LayerNorm ×10, Erf, BatchNorm ×1, PRelu ×1 |

8-bit MatMulNBits = block 32, fp16 scales, zero 128 (`crates/tools/src/nbits.rs:1-16`; 1x1 Conv rewritten as
Transpose-MatMulNBits-Add-Transpose; blocks 64/128 ran at half speed on ORT's WebGPU). Other big weights int8 per
channel + Cast/Mul folded at load (`crates/tools/src/int8.rs`). Constants: 10 styles (`style_ttl`, `style_dp`),
`latent_dim 24 × chunk_compress_factor 6`, `base_chunk_size 512`, 44.1 kHz (`tts.json`).

The ~3,000 shape/Constant/Cast/Transpose nodes in the TTS graphs are ONNX export plumbing: a hand-written model in Rust
needs none of them. Real layer inventory to write: ConvNeXt-style 1-D blocks (depthwise Conv k≈7 + pointwise
MatMul + LayerNorm + GELU), multi-head attention (text encoder, vector estimator cross-attn to text), timestep
sin/cos embedding, vocoder upsampling convs. Confirm architecture from Supertone's reference code before writing
kernels.

---

## 8. What a pure-Rust version needs

### 8.1 Audio output
- **Recommended: AudioWorklet running a Rust mixer.** One `AudioWorkletNode` whose processor instantiates the same wasm
  module with shared memory (wasm threads: `SharedArrayBuffer`, the page is already cross-origin isolated for ORT
  threads, `ml/ort.ts:54`). The game thread pushes commands (play/stop/set-target/voice-start) into a lock-free SPSC
  ring; buffers (sounds, IRs, voice clips) live in shared memory, referenced by id. The worklet renders 128-frame
  quanta: per voice resample (playbackRate, linear or 4-tap), gain, biquad, equal-power pan, sends; per bus 3
  convolvers (uniformly partitioned FFT, IRs < 1 s → e.g. 128-frame partitions, `realfft`/`rustfft`), distance filter,
  duck, limiter (own look-ahead or feed-forward compressor; Chrome's +1.7 dB make-up is not required), master.
- Hard parts: wasm-bindgen glue inside `AudioWorkletGlobalScope` (no `TextDecoder`, no `fetch`; pass the compiled
  `WebAssembly.Module` + memory via `processorOptions`; known pattern from wasm-bindgen's "wasm-audio-worklet"
  example); no allocation on the audio thread; a JS `AudioWorkletProcessor` subclass shim (~20 lines) is unavoidable
  (`registerProcessor` needs a JS class). Autoplay unlock, `visibilitychange`, focus/blur, `getOutputTimestamp`/
  `outputLatency` stay as web-sys calls on the main thread.
- `cpal` (wasm backend) schedules `AudioBufferSourceNode`s from the main thread: higher latency, main-thread jank =
  audio glitches; not recommended. Alternative low-effort path: keep native Web Audio nodes driven from Rust via
  web-sys (1:1 with today's graph, Chrome's DSP) — fastest to ship, but every node op crosses into JS.
- Footstep timing needs the audio clock ↔ frame clock offset (today `getOutputTimestamp`); with a worklet, post
  `currentFrame` back periodically.

### 8.2 TTS and LLM inference
- **Options**: `burn` (wgpu backend runs on WebGPU; `burn-import` ONNX lacks `MatMulNBits`, `GroupQueryAttention`,
  `GatherBlockQuantized`; would need custom kernels anyway), `candle` (no WebGPU backend upstream; wasm CPU with
  simd128 only — viable as the CPU fallback), `wonnx` (unmaintained, op coverage far short), `wgml`/`ratchet`-style
  WebGPU LLM runtimes (ratchet targets exactly browser WebGPU inference of small models; check maintenance).
- **Recommended for best performance**: our own fixed-architecture runtime on wgpu with hand-written WGSL: the graphs
  are fixed, small and known; a hand-written forward pass removes ~3,000 plumbing nodes, every per-op dispatch overhead,
  and the readback/session costs. Kernels needed:
  - LLM decode: 4-bit block GEMV (dequant in-register, subgroup reductions where available, `shader-f16` when present),
    RMSNorm (+fused residual), RoPE, GQA attention over a KV cache (≤4096 positions), short causal conv with rolling
    state, SiLU-gated MLP, 4-bit embedding gather, logits GEMV (64,400 × hidden) and **on-GPU sampling**
    (penalty + top-k 40 + top-p + temperature + barred-token mask + seeded RNG in one or two dispatches; ORT's
    bitonic TopK made this slower, a single-workgroup 40-entry select over 64k does not). Avoids the 1.9 ms/token logits
    readback; read back one u32. Prefill: batched GEMM (tiled 4-bit dequant matmul).
  - LLM state cache: `PrefixCache` = keep GPU KV/conv buffers per prefix (copy-on-extend or ref-counted pages).
  - TTS: 8-bit block-32 GEMM, depthwise 1-D conv, LayerNorm, GELU (erf), softmax attention, sin/cos timestep embed,
    vocoder convs; latent stays on GPU across the 6 steps (as today); duration predictor is tiny (could run on CPU).
  - Weight format: convert at fetch time in `crates/tools` (already parses ONNX protobuf: `nbits.rs`, `int8.rs`,
    `llmslim.rs`, `fp16.rs`) into a flat tensor file (safetensors-style, aligned, gzipped), loaded straight into
    GPU buffers; SHA-256 pinning stays.
- **CPU fallback**: own wasm SIMD kernels (simd128, relaxed-simd dot products where supported) with threads
  (`wasm-bindgen-rayon`). The memory note says the 4-bit CPU path was slow because ORT unpacks all weights every
  token; an int8 GEMV ran 20–35 tok/s. A fused 4-bit unpack-in-register GEMV should land near the int8 number without
  shipping a 590 MB file. Keep `cpuThreads` = min(2, cores − 3).
- **Tokenizer**: `tokenizers` crate (`default-features = false`, `unstable_wasm` → fancy-regex, no onig) works in
  wasm but is heavy (size); a hand-written byte-level BPE (64k vocab, rank map, the one pre-tokenizer regex as a
  scanner) is ~300 lines and only needs encode/decode/token_to_id. Must reproduce HF's output exactly (golden test
  against `tokenizer.json` on the prompt corpus).
- **Determinism**: voice clip cache and `check:voice` golden hashes rely on bit-identical output per (voice, text)
  (seeded noise ported exactly: FNV-1a, the hashed uniform, Box–Muller with `libm` log/cos). A new runtime changes the
  float results → re-bless goldens, bump `MODEL_ID` (`voice/service.svelte.ts:68`). GPU ≠ CPU rounding already today
  (goldens only hold on CPU, `tools/voice/check.mjs:14-15`). LLM greedy golden text (`check:llm`) likewise re-blessed;
  sampling uses `mulberry32` (`game/noise`), port exactly.
- **Native checks become cargo tests**: `tools/voice/check.mjs` and `tools/llm/check.mjs` run TS + ORT under Bun today;
  with Rust inference they become native `cargo test`/bins (wgpu native or the CPU path), sharing the code the game
  runs.

### 8.3 Threads and GPU devices
- Today: 4 threads besides the page for media: sound worker, TTS worker, LLM worker (each with its own WebGPU device),
  plus Web Audio's own thread. GPU arbitration is only `inferenceSlot` (one ML job at a time) — the renderer's frames
  are not coordinated with ML at all except by `holdInference` and the director's slow-frame watch.
- Pure Rust, option A (simplest port): keep ML in workers with their own wgpu devices; same `inferenceSlot` queue.
- Option B (best for frame pacing): ML compute passes on the renderer's own wgpu device, submitted between frames under
  a per-frame GPU time budget (timestamp queries), tokens/denoise steps as resumable jobs. Removes the 2nd/3rd device's
  memory and lets the GPU-driven renderer schedule ML around its own work. Cost: everything ML lives where the renderer
  lives (main thread or a render worker with OffscreenCanvas); readbacks are async `map_async`.

### 8.4 Browser APIs that remain (through web-sys)
AudioContext + AudioWorklet (+ JS processor shim), user-gesture/visibility/focus events, `navigator.gpu` adapter probe,
Cache API + fetch with progress, `DecompressionStream` (or Rust inflate), SubtleCrypto or `sha2`, `localStorage`
(bench/device-test results), `navigator.hardwareConcurrency`, `crossOriginIsolated`, `measureUserAgentSpecificMemory`
(bench only), `performance.now()`. Debug globals to keep for `tools/`: `window.__bench.sound()`, `.mix()`,
`.soundOf(...)` (`game/session.ts:2486-2496`), `window.__voices` (`.heard`, `.writer.log`), `window.__llmBench()`, and
the bench pages `voice-bench.html` / `llm-bench.html` exposing `perf()` for `tools/voice/bench.mjs`,
`tools/llm/bench.mjs`, `tools/llm/devices.mjs`.

### 8.5 Test coverage map (web/tests)
| Area | Tests |
|---|---|
| Mix levels, LUFS | `sounds.test.ts` (6) |
| Space/acoustics | `space.test.ts` (9) |
| Footsteps | `footsteps.test.ts` (6) |
| Street/weather | `outside.test.ts` (4) |
| Event rules | `events.test.ts` (12) |
| Use → sound | `worldSoundOf.test.ts` (5) |
| Playlist | `music.test.ts` (1) |
| Birds (with renderer) | `birds.test.ts` (4) |
| Voice busy judge | `voiceBusyShare.test.ts` (2) |
| LLM positions / restart / CPU graph | `llmPositions.test.ts` (3), `llmRestart.test.ts` (1), `llmCpuGraph.test.ts` (2) |
| Inference schedule | `inferenceSchedule.test.ts` (6) |
| Line cleaning, asset SHA | `talkClean.test.ts` |
| Rust | `crates/sound` 36, `crates/sound-wasm` 1, `crates/voice` 38 |
| Not unit-tested | `world.ts` director loop, `voice/index.ts` director, `mixer.ts`, `player.ts`, `supertonic.ts` (only via `tools/voice/check.mjs`), `generate.ts` sampling (via `tools/llm/check.mjs`), `prompt.ts`/`context.ts` (via `check:llm`), device test |
