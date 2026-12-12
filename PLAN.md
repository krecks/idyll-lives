# Idyll Lives: Technical Plan

*Status: **v0.13.0** is the latest release; what each release brought, and the history behind these notes, is in [CHANGELOG.md](CHANGELOG.md) and git.*

A home-building game with a living simulation that runs entirely in the browser: a Rust/WASM simulation core, a Rust client (wgpu renderer on WebGPU, its own interface, game layer, audio, voices and language model), and saves stored in the browser. Everything is Rust; the only JavaScript is what wasm-bindgen and `cargo client-loader` generate.

## Game direction: build your home, then watch it live

**Building and designing your home is the main activity. The residents live in it on their own, and you watch them, like an aquarium or an ant farm.** You build everything; the simulation does the rest.

- **Watching is the default.** Left alone, Live mode directs its own camera: it glides to conversations, fights, first kisses, someone trying out the thing you just built, guests arriving, and otherwise slowly orbits the house or looks into a room. Any input hands the camera back.
- **You steer, you don't command.** Each resident has a **planner**: a weekly calendar of routines ("train 1 h at 18:00 Mon/Wed/Fri", "sleep 23–7", "cook dinner") and life goals ("get a job", "get promoted", "find love"). Routines are a strong nudge, not an order: urgent needs and traits can win, and mood and discipline decide how well residents stick to them. Residents also suggest goals of their own. Direct control (click an object, talk to someone) stays available from the Inspect panel.
- **The house matters.** Room size, light, decor, cleanliness and what a room is for change how residents feel and what they choose. A missing bed or toilet has visible consequences. Residents form opinions about rooms and wish for things, and wishes and planner gaps link straight to the catalog. Watching tells you what to build next.
- **Lives move on.** Residents find and lose jobs on their own, age, fall in love, move in together, have children, grow old, move out or pass away; newcomers arrive in empty houses. The house has to grow with the family.
- **One home, a living town.** You build one home; the rest of the neighbourhood keeps simulating and neighbours visit.
- **Creative or Living.** Each game is either Creative (building is free) or Living (the residents earn the money). Build and Buy mode pause time.
- **Start from an empty lot** or a ready-made house, with a family you design, a random one, or none yet ("build first, they move in later").

**Ground rules (from the project owner):**
- **Performance is the top priority.** The CPU runs the game logic; the GPU does everything visual.
- **Desktop only.** No mobile or tablet targets.
- **No minimum machine** (set by the owner, 2026-11-23): nothing in the game is held back for a particular machine. (The Apple M1 (2020) the owner set as the floor on 2026-11-03 is dropped as a reference.)
- **Modular and easy to maintain.** The project will be heavily adapted; every concern lives in its own module behind a small interface.
- **Art will be replaced.** Code and content refer to assets only by key; files are swapped through the asset manifest or override packs.
- **Art style:** modern, minimalist and stylised.

## Status

| Area | State |
|---|---|
| Sim core (`crates/sim-core`) | Needs, utility AI with smart objects, A* pathfinding, lots, rooms and storeys, mesh generation. A whole **town**: plots, households, places with opening hours, flats, farms, up to 768 residents (`MAX_SIMS`). **Social life**: directional relationships, data-driven social interactions, feelings and emotions, partners, fights, story events. **Daily life**: 1000 careers (25 categories × 4 tracks × grades A–J), 13 skills, weekly rent and bills, cooking, babies, chores, a planner of routines and goals. **Getting about**: walking, bikes, e-scooters, households' cars, lifts and a shared work taxi over a road graph with junctions, lights and right-hand traffic on its own drive clock. **Time**: 20 ticks a real second, 25 a game minute (a game day is 30 real minutes at normal speed). **Build/buy**: placement, walls (straight and diagonal), doors, windows, stairs, basements, land shaping. Lots nobody watches run at lower detail (`lod.rs`). Save format 44. |
| Sim worker | `crates/sim-worker`: sim-core at 20 steps/s; triple-buffered snapshot over `SharedArrayBuffer`; commands and world updates as JSON. |
| Renderer | `crates/client/render`: wgpu on WebGPU only, GPU culling and skinning, held frames, three presets (Low, Medium, High), Classic and Soft shading, time-of-day light, mirrors, room-masked lamps, town view to 900 m with far versions and tree impostors. |
| Interface | `crates/client/ui`: Rust, painted by the renderer, with an ARIA mirror. Main menu over a live town, New game in five steps (Land → Streets & zones → Build → Household → Home), the household creator with 3D residents, Live HUD, Build mode, planner, walk mode, settings, saves. |
| Audio, voices, language model | `crates/sound` (synthesised sounds and music), `crates/client/audio-engine` (worklet mixer), `crates/voice` + `crates/client/ml` (Supertonic voices and the LFM2.5 language model, our own runtime on WebGPU, CPU fallback). |
| Not yet | See Open points and the Roadmap: furniture resizing for the objects it suits, more languages (see Languages), smarter thoughts. |

### Startup performance
- The renderer (device, pipelines, cached meshes, landscape) is owned by a long-lived game host and reused across sessions; sessions only swap world contents.
- The latest save is prepared in the background once the main menu has settled, so Continue is a fade. A new game fetches every file the viewed house needs on its loading screen before the world is built; the rest of the town and the catalog stream in the background (`crates/client/logic/src/stream_plan.rs`). The loading screen also waits (up to 5 s once the home is drawn) for the game's first sounds: each Build tab's next piece of music, the lot's loops and the rooms' echoes (`Hub::warm`).
- The content, house templates and manifests arrive in one `bundle.json`; the service worker keeps the build's hashed files for returning players. Pipelines are created while the player is still in a menu.

### Languages
The game is **English only for now; other languages will follow, for text and for the resident voices.** Until then, new work keeps translation possible:
- **The simulation speaks in ids and numbers, never sentences.** Story events carry kinds, residents, numbers, skill/career/goal indices; planner outcomes carry reason codes; goal text is formatted in the UI from the content's template (`goalText`). Remaining exceptions to clean up: command errors are English strings shown as toasts (they should become codes with parameters), and the journal's event templates and content labels are English text inside the content files.
- **Text comes from content by id.** Labels (needs, skills, activities, goals, objects, feelings, story templates in `events`) stay in content; translations will be locale files that override them by id (e.g. `content/locales/<lang>.json`), loaded like content packs. Templates use named placeholders (`{a}`, `{skill}`, `{n}`), not word order.
- **Interface strings** are still written in the interface's code (`crates/client/ui`); they move to a string table when the first second language starts. Numbers, money and times go through formatting helpers (`crates/client/logic/src/format.rs`) so they can switch to `Intl` per locale.
- **Voices** are recorded or synthesised per language; spoken lines are keyed, not looked up by English text.

### Balance targets (Living mode)
What Living mode should feel like: a working household saves about a room's worth or less per week (median $100 to two rooms, about $2,000), nobody holds more than $50k after 60 days, residents climb at most 8 grades (6 on average) in 60 days: nobody climbs from A to J (measured over 60 game days with the content below).
- Now (careers paced, 0.7.0): grades $12–60/h bent by each track's `payFactor`; a shift fills `performancePerShift` 18 at the entry grade, ±`performancePerMood` 20 by mood and `performancePerFit` 2 per spare skill level, divided by 1 + grade × `performanceSlowdown` 0.15: the first promotion after 4–5 workdays, A to J in about 50 workdays happy. Median $1,640–1,975, richest $37–43k, 4.4–4.8 grades on average, at most 8.
- Goal ideas nobody answers are taken on after two days (`planner.suggestionDays`), so an idle household still has something to work toward.

### Open points
- **Left open by 0.8.4** (the audits and the model gate at zero): artkit's `uv::along` still shears a tapering sweep's texture (dropping the ring scale stretched the trees' bark: reverted); a faint white strip runs from a house onto empty grass in the menu still (Elmview, right of centre); no toddler stage: a 2-year-old is a child and may shower alone (a stage 2–4 washed in a bath would need homes with baths).
- **Cars for more than work and school:** residents walk to visits, the park and the shops; trips there could go by car too.
- **Tree impostors: good enough for now** (`crates/client/render/src/plants/bake.rs`): the far woods are baked cards blended between 16 views. Left: a slight blue shift by night halfway through a blend, and a fade at the 250 m switch if the change still shows.
- **Left open by the real town** (0.8.3, `feat/real-town`):
  - Choose Home names a flat's floor but can't open its storey: the menus' town never opens a building (it carries ground storeys only, `crates/client/worldgen/src/town_preview.rs`).
  - In the cutaway a closed part's lid lies at the walls' stub; the back walls and partitions the cutaway leaves standing round it show their inner faces over it.
  - Build's high street is as dense as the generator's (90 % of its shops) but not in its continuous rows: Build's named shops don't go into parades along the high street first (`macro_/pieces.rs` `named_lots`).
  - Partial paving tiles are painted cell by cell on the far map, where anti-aliasing could leave a faint seam (none seen).
  - Mountain towns' small, steep centres get no buildings of flats; the inn gets no flats over it and a restaurant only 8 times in 10; the leisure centre and the church have no storey above, and the hotel, school and town hall no third.
  - The built gate measures a building of flats' far box a little lighter than its dressed walls (30 of 255 against 28) and the restaurant's mansard at 19° near against 45° far; both were within the limits when the samples stood turned (baseline in `tools/art/gate-baseline.json`).
  - The dense pass's approaches along country roads into town keep their own corner rule (`dense.rs` `COUNTRY_CORNER`), apart from `road_meets`.
  - Villages with lots out along the country road into them can't be moved in step 2 (their outskirts reach the town only through them).
  - The bench: the town view's spots are stepped home first; `cargo webbench check` still loads a page per job and sleeps fixed times; why the sun's still-caster picture is drawn again twice a sun step over the home is not looked into.
- **Left open by 0.7.0** (for the owner): the money balance after faster promotions, the 30-minute late grace, only four idea toasts at once, nothing to drink for a host to serve, and Big towns' rush-hour traffic (a preview). (Parked cars take up the tiles their bodies reach a quarter of a metre into, their door spots and the walkway between two in a row of bays left open: 2026-12-12.)

### Open from the Rust port
The port is finished (v0.10.x); these were left open by its parity review:
- **Draw counts** over the port's targets (Medium orbit about 650 against 160; wide about 1,180 against 220): what is left is one indirect draw per distinct mesh; going lower needs cluster vertex pulling in every surface shader. Draw count is not the GPU cost here.
- **Low preset CPU** about 1.04–1.15 ms a frame against a target of 1.0 (per-resident pose work and the street's streaming units).
- **Town view at 783 m on High:** about 10.5 ms a frame against 9 (the GPU's main pass draws 9 M triangles; a far-version rule past 400 m wins 0.7 ms but changes the picture: owner's call).
- **First focus switch to a lot:** about 540 ms against the old client's 468 (new templates, the street chunk plan and maps, about 160 ms of the thread; the street attach about 65 ms).
- **Binary wire** between sim and client in place of JSON: measured not to pay (2026-12-11, `cargo webbench profile`'s `Sim` line, a Big town and a City, speeds 1, 3 and 4, 90 s, three runs, a loaded machine). What a step sends after its ticks (the snapshot, the world, items, lamps, ui) is 0.4–0.6 ms at 1× and 1.0–1.6 ms at 10×, about a tenth of the step; the JSON is 0.1–1 MB a second and the client reads it in 0.6–3.9 ms a second, its worst message 2.3 ms. A binary wire would save part of that tenth, and none of the steps over budget below.
- **The sim at 10× in a Big town or a City** (same runs): a step averages 8–17 ms of its 16.7 ms (measured at 60 steps a second; a step has 50 ms at 20), about 90 % of it the ticks, and nearly every second has one over budget (worst 60–119 ms; 55–58 steps a second in some runs). Natively (`WATCH=780 FEATURES=profile tools/bench/tiers.sh`): `step_sim` 38 %, `life::update` 20 % (its residents' loop), `privacy::refresh` 11 %; step p99 11 ms, worst 112 ms at 08:00. Threads don't fit as they stand: `step_sim` runs the residents in order, each seeing those before it already moved (`Others`), on one random stream and one search budget, and `life::update` writes the world (cars, taxis) per resident; splitting them into a read and a write phase would change every golden. The worst steps were bursts, spread since: every idle resident choosing in the same tick after a load (now at most `PICK_BUDGET` 4 a tick, in turn round the town from the first turned away, and whoever has waited `PICK_WAIT_MOST` regardless, `world/tick/search.rs`), the whole town's goal review at 07:00, most of it neighbours buying what they want (now each resident at their own random tick of the hour, `REVIEW_TICKS`; one a tick was 5× the work, each purchase having the homes' offers and rooms worked out again) and the taxis' kerbs found in the first taxi plan (now at load). Over 48 game hours (seaside Big town, `WATCH=780`, instructions retired): worst step 2,658 M → 709 M, p99.9 309 M → 300 M. Left: the first taxi plan (709 M), the first tick after a load (680 M), something at midnight (673 M); path searches on helper workers are next.
- **The orbit camera's feel** after its clean-room rewrite: awaits the owner's judgment in play.
- Measures put off: two-phase HZB occlusion against the last frame's depth; a 24-byte static vertex; a `relaxed-simd` ML build if the CPU path stays.

### Catalog gaps left to plan
Not built: no catalog entry and no art. Recorded so the gaps aren't lost.
- **Heating and cooling:** a radiator, a space heater, an air-conditioning unit and a thermostat. Heating is implicit today: rooms are warm with nothing in them, so a radiator or a thermostat would need the sim to know a room's temperature first.
- **Aquarium and fish tank:** no pet animals of any kind: only `dogHouse` and `statueCat` stand in for them. A tank would be decor with a feeding use, not a pet.
- **Toddler stage:** no cot, cradle, potty, changing table, stair gate, toddler bed or toddler toys, and none is added. Kept as decided: "no toddler stage: a 2-year-old is a child" (Open points above), and `kids.json` starts at `kidsTable`, `kidsChair` and `kidsBedCar`; the furniture alone would contradict the stage.

### Roadmap

| Release | Theme | Done when |
|---|---|---|
| next | Big towns' traffic finished | Rush-hour jams in view of a big town gone. Faster cars and bikes came with the traffic's own clock (0.8.0), varied starts with jobs starting across the morning (0.9.0); a per-household departure spread on top (`life::commute::early`) made the full fill worse and is left at 0 (`EARLY_MOST`). Since (2026-12-12): a household stays on at work up to 15 minutes after its shift (`LATE_MOST`: evening hold-ups in view 9 % fewer on seed bases 0–5, 30 jammed an island town); a car waiting at the edge of the seen area for one in sight that waits for it in turn drives on out of sight (Whin Edge: a dozen cars held for good); a car pulling over is drawn turned into the move (`Car::steer`); a driveway takes the side of its house clear of a junction where it has the choice; the sampler's side-by-side roads, extra court, steep ramp, lost parking bay and thin centre fixed. Left: gridlocks in two or three of the 228 sample worlds of seed bases 0–5 (72 cars held up in view, Larchridge and Gannetwick; Salmonton before: two work taxis, one turned round backing into the other, backing off by turns for good: `unjam` and `back_off`); `EARLY_MOST` again with the `Rush` lines; the sampler's motorway cut more than 8 m on two mountain worlds (seed bases 6 and 44: `clears_under` lets the road under stand higher than the deck's fill allows) and a mountain city short of homes (seed base 6); driveways by a junction on lots with room for one side only (161 in the 228 worlds, printed by the generated-world run); the bike rider in town over 2 hours on seed base 1 (on `main` too). |
| later | Furniture resizing again | Buy mode's resize arrows come back (taken out of build mode; a door's or window's arrows, `crates/client/render/src/interact/handles.rs`, show how) for the objects it suits, once moving parts follow a resize well (a fridge stretched wide, a wall bed); see [docs/design/objects.md](docs/design/objects.md). |
| later | Smarter thoughts (research done 2026-11-01) | The language model also writes thoughts for actions the utility AI already chose, feeding Resident voices. The utility AI keeps deciding; a model may at most re-rank its top-3 shortlist, entering the sim as a recorded command so saves and replays stay deterministic. *(No behaviour or save change. Measured 2026-11-01: 1.21 decisions per resident per game hour, 0.75 of them with a shortlist, the top candidate holding 45 % of the top three's weight and the second within 10 % in a fifth of those — so the re-rank has little to reorder, and 38 % of decisions have nothing to choose at all.)* |

### Known limits
- **Diagonal walls (limits):** movement stays on whole tiles, so the tile a diagonal wall crosses is closed to walking and furniture (its two half-triangles are dead space; a diagonal door tile is walked through). Residents do walk the corridor between two parallel diagonals. Roofs: a convex indoor outline with diagonal sides gets an exact hip roof over that outline; other shapes (e.g. an L with a diagonal corner) get the usual rectangles over their tiles, with split tiles covered whole (a deeper eave over the outdoor half). Neighbours' houses with diagonals are drawn as their bounding box. Landscape trees aren't removed when a room is built over them (straight walls too).

## Architecture

The threads and the crate boundaries are in [README.md](README.md#architecture). In short:

- **Sim and render are separate.** The simulation runs at a fixed 20 Hz in its own worker (`sim-worker`) and writes one compact snapshot a tick, triple-buffered in a `SharedArrayBuffer`; the client worker reads the newest and interpolates. A slow frame never slows the sim, and a sim spike never drops a frame.
- **The snapshot layout is defined once in Rust** (`crates/sim-core/src/snapshot.rs`), so the two sides can't drift apart.
- **Commands and world updates** are JSON bytes over `postMessage`, applied between ticks; the HUD takes changes at about 10 Hz (`crates/client/logic/src/ui_updates.rs`): keyed by id, details only for the player's household and the inspected resident.
- **The client** (game, interface and renderer) runs in a worker on an `OffscreenCanvas`; a small main-thread shell (`crates/client/shell`) forwards input and holds what only the page has (storage, audio worklet, the ARIA mirror). Job workers run world generation and sound synthesis; an ML worker runs speech and the language model.
- **No allocations** in the frame loop or the sim tick.
- **Cross-origin isolation** (`COOP: same-origin`, `COEP: require-corp`) is required for `SharedArrayBuffer`: `cargo serve` sends the headers, and on GitHub Pages the service worker (`crates/client/sw`, written as `isolation-sw.js`) adds them.

---

## Simulation core (Rust)

Pure Rust crate `sim-core` with **no browser dependencies**. It is tested and benchmarked natively with `cargo test` / `cargo run -p sim-core --example tickbench`; `sim-worker` runs it in its Web Worker.

| System | Design |
|---|---|
| **Data model** | Data-oriented: structure-of-arrays storage with generational IDs. No ECS framework, to keep the WASM small and the code fast. |
| **Time** | Fixed 20 Hz tick, 25 ticks a game minute (a game day is 30 real minutes at normal speed); game clock with pause / 1× / 2× / 3× (3× = more ticks per real second, capped). Deterministic, seeded RNG. |
| **Needs and mood** | Hunger, energy, bladder, hygiene, fun, social, comfort, environment. Each decays along a curve; mood = weighted sum + feelings (temporary modifiers). |
| **AI ("smart objects")** | Objects *advertise* interactions with need deltas. Each resident scores them with need-weighted utility curves, distance cost and personality modifiers, then picks from the top-N with weighted randomness. Player commands go to a queue and override autonomy. This is the proven smart-object model of classic life sims. |
| **Interactions** | Small state machines: route to slot → animate → apply effects → exit. Multi-resident interactions (talking, sharing a sofa) reserve object slots. |
| **Pathfinding** | Tile grid (1 m tiles, 4 sub-positions); walls block tile edges; doors are portals. A* with Jump Point Search, a cached room-level graph for long routes, string-pulling for smooth paths. Slot reservation plus simple local avoidance between residents. |
| **Lot / build** | Multi-level tile grid; walls on edges, plus diagonal walls corner to corner across a tile (one per tile; rooms are found per half tile, so the two halves can be inside and outside); rooms found by flood fill (used by the AI, room lighting and cutaway). **Rust generates wall/floor meshes** into WASM memory; the renderer uploads them directly. |
| **Picking** | On the CPU in the client (`crates/client/render/src/interact/pick.rs`), against what's drawn of an object; no GPU readback. |
| **Saving** | JSON with a versioned schema (`SAVE_VERSION` in `crates/sim-core/src/save/mod.rs`, 43 since 0.8.4; no older save opens and none is migrated: until 1.0 a change of format leaves the saves before it behind), stored in IndexedDB (`crates/client/game/src/persist.rs`, with a `meta` store for the lists). The worker writes the save, so the frame never stalls. |

Performance budget: a sim tick under **1 ms for 8 residents** and under **3 ms for 50 residents**. WASM SIMD (`+simd128`) is required: the wasm crates refuse to build for wasm32 without it (a `RUSTFLAGS` in the environment replaces `.cargo/config.toml`'s). Release wasm: `lto = "fat"`, `opt-level = 3`, `panic = "abort"`, binaryen's `wasm-opt -O3`, names stripped, never `-tnh` (every panic is a trap). Big worlds are measured with `tools/bench/tiers.sh` (`crates/sim-core/tests/big_world.rs`).

---

## Rendering and look

**Art direction: "warm miniature diorama".** Stylised low-to-mid-poly models, soft PBR materials, a toy-like scale feel. Classic (physically based) is the default shading; Soft is a setting.

As built (`crates/client/render`, wgpu on WebGPU only, no WebGL fallback):
- **GPU-driven:** one compute pass skins the residents and culls every instance (`wgsl/cull.wgsl`), writing indirect draws; models are instanced by template, residents too. The CPU never loops over objects to draw them.
- **Held frames:** a view that doesn't change isn't drawn again (`policy/held.rs`); paused games and the menus' town cost nothing while still.
- **Shadows:** one sun shadow map round the viewed lot, its still casters kept and drawn again only when the light or a caster changes; lamp shadows on a small budget.
- **Lamps:** clustered, each lit lamp kept to its own room on Medium and High (`rooms.rs`); garden and street lamps light pools on the lawn.
- **Post:** contact shading (screen-space occlusion) on Medium and High, bloom on lights, ACES tone mapping, a vignette and a night grade, FXAA.
- **Far views:** the street's houses in far versions, the far woods as baked impostor cards (`plants/bake.rs`).
- **Presets:** Low, Medium and High and what each costs are in `crates/client/base/src/quality.rs`; `?diag=` switches leave features out to measure them (README).

**No hardware target** (owner, 2026-11-23): nothing is held back for a particular machine. Low is for older laptops, best effort.

---

## UI (Rust)

- The interface is Rust in the client worker (`crates/client/ui`): layout by taffy, text by cosmic-text from the shipped Inter font, painted by the renderer; an invisible ARIA mirror on the main thread for screen readers and the bench's selectors.
- Visual language: frosted glass panels, soft shadows, rounded geometry, one accent colour per mode (Live / Build / Buy).
- Panels: resident portrait and mood, needs, the pie menu at the cursor, action queue, clock and speed, the Build catalog with 3D pictures drawn once and cached.
- Accessibility: keyboard paths through every widget, reduced motion (stills wind, water, camera flights), scalable UI.
- Performance rules: the HUD takes changes at about 10 Hz, not every frame; long lists are virtual; pictures load lazily.

---

## Assets (replaceable by design)

- **Everything is referenced by key.** Content and code ask for `model.fridge`, `icon.need.hunger`, `material.wall` or `look.coral`, never for a file path.
- **`web/public/assets/manifest.json`** maps keys to files (`url`). Entry types: `model`, `material`, `icon`, `image`, `sprite`, `look`.
- **Override packs:** manifests listed in `packs` override keys, so a new art set is a folder plus one line, with no code changes.
- **Graceful fallback:** a missing model, or one whose file fails, is drawn as a plain box in its place (placed objects, so they can still be clicked, buy mode's copy in hand, the town's and public places' things, food and carried things, catalog pictures; the landscape and foliage are left out), a failed file is tried again in the background and drawn as soon as it comes (the landscape's plants and the selection marker too, built again on their own, without the world), and a missing icon is a neutral glyph, so broken art never breaks the game.
- Format for real art: **glTF 2.0**. Every object's model is generated in Rust (`crates/art` on the kernel `crates/artkit`, `cargo art`, checked by `cargo check-glb`; the standard is [docs/design/objects.md](docs/design/objects.md), the guide [crates/art/README.md](crates/art/README.md)), its materials mapped to the game's finishes. The loader bakes transforms so instancing keeps working.
- **Compression is automatic:** production builds run `cargo assets` (`crates/dev/src/assets.rs`: KTX2 textures, quantised meshopt geometry, gzipped character data; cached in `web/.assets`, index `assets/optimized.json`), and loaders fall back to the source file if a copy fails. Sources stay editable; the dev server serves them, and `LL_ASSETS=source` builds without copies. The textures are GPU-ready blocks read as they are and the meshopt geometry is decoded in Rust (`crates/client/render/src/assets`), so no decoder is shipped. Packs outside `public/assets` load as they are.
- Library: CC0 textures and sky lighting (Poly Haven, ambientCG), models generated in Rust for the game (`cargo art`), and residents generated in code (`cargo characters`): a **modular character system** (body + head + hair + outfits on one skeleton) for the household creator. No downloaded models are used (`web/public/assets/CREDITS.md`).

---

## Repository layout

```
idyll-lives/
├─ crates/
│  ├─ sim-core/        # the simulation: every game rule, saves, geometry; no browser deps, native tests
│  ├─ sim-worker/      # sim-core in its web worker at 20 steps/s, the shared snapshot and the wire
│  ├─ sound/           # every sound the game makes, synthesised
│  ├─ voice/           # resident voices: phonemizer (mouth shapes), voice shaping (PSOLA), resampling
│  ├─ client/          # the game in the browser, one crate a folder:
│  │                   #   base, logic, scene, worldgen, media (engine-free), render (wgpu), ui (interface),
│  │                   #   game (session, Build, menus), app (client worker entry, bench and dev pages),
│  │                   #   web (browser APIs), shell (main thread), sw (service worker),
│  │                   #   audio, audio-engine (worklet mixer), ml (speech and language model)
│  ├─ artkit/          # the models' kernel: shapes, forms, parts, clips, botany, shading, the .glb writer
│  ├─ art/             # the item models: cargo art and its families (nature, outside, packs, rooms, things, wet)
│  ├─ bench/           # ll-bench: the browser benches (cargo webbench), Chromium over CDP
│  └─ tools/           # ll-tools: the Rust tools behind the cargo aliases in .cargo/config.toml
├─ web/
│  ├─ public/content/  # gameplay data: needs, objects, careers, houses, voice lines (JSON)
│  └─ public/assets/   # asset manifest, models, textures, icons, packs, CREDITS.md
├─ tools/              # CI, pin and bench scripts; the models' gate files (tools/art), the clip baseline (tools/characters)
├─ docs/               # playing guide, content packs, the objects standard, screenshots
└─ CLAUDE.md, PLAN.md, README.md, CHANGELOG.md
```

The snapshot memory layout is **defined once in Rust** (`sim-core/src/snapshot.rs`) and read by the client at startup, so the two sides can't drift apart.

---
### Names

- Characters are called **residents** in everything a player or pack author reads.
- The temporary mood modifiers are called **feelings**. Content packs and saves written with the
  old key names still load (serde aliases in sim-core, `LEGACY_KEYS` in its content merger).
- Kept on purpose: the repository folder, the crate names `sim-core` / `sim-worker` ("sim" for
  simulation), code identifiers such as `sim` and `SimView`, and the browser storage keys
  (the IndexedDB database, settings, blueprints, the voice speed test and the voice and
  item-picture caches keep the names of earlier versions) so existing saves, settings, blueprints
  and downloads survive.
