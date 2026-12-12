# Idyll Lives

A home-building game with a living town, in the browser: you build and furnish a home, and its residents live in it on their own while you watch. The whole game is Rust compiled to WebAssembly: the simulation, its own renderer on WebGPU (wgpu) and its own interface. Desktop only.

**▶ Play it in your browser: https://krecks.github.io/idyll-lives/** (desktop Chrome, Edge, Brave or Firefox: the game needs WebGPU, and there is no WebGL fallback; Safari and iOS are not supported). The voices and the language model for residents' lines use WebGPU when they can and otherwise run on the processor (Settings, Voices, Runs on), where the language model writes too slowly for most lines.

## Screenshots

![A household at home in Live mode on a Saturday morning: the Wolfs talking by the dining table, with the household strip below](docs/screenshots/live.jpg)

<table>
<tr>
<td width="50%"><img src="docs/screenshots/night.jpg" alt="The same home at night, its lamps lit"><br><em>Night: the lamps light their rooms, switched on by residents as they come in or by a click.</em></td>
<td width="50%"><img src="docs/screenshots/build.jpg" alt="Build mode with the catalog open"><br><em>Build › Furnish: 608 objects, every one generated in code.</em></td>
</tr>
<tr>
<td><img src="docs/screenshots/neighbourhood.jpg" alt="Step 4 of a new game: the town's households as cards and as tags on the generated town, among its places, with fields round it"><br><em>A new game: a generated town and the households who live there.</em></td>
<td><img src="docs/screenshots/creation.jpg" alt="Creating a resident: the Look tab, with face sliders and hair"><br><em>Creation: make your own household, from babies to elders.</em></td>
</tr>
<tr>
<td><img src="docs/screenshots/town.jpg" alt="The town view over a main town: the square with its market and the church, shops with flats over them, terraces, a car park, and fields and the motorway beyond"><br><em>The town view: every building a home, flats or a place to go, and the whole town keeps living while you look at one home.</em></td>
<td><img src="docs/screenshots/menu.jpg" alt="The main menu over the last world made, at golden hour, the motorway and a farm in front"><br><em>The main menu.</em></td>
</tr>
</table>

## Playing

Build a home and watch the people who live in it.

- **Start:** New game goes in five steps: the land (a countryside, a river valley, an island, …, shaped with brushes if you like), its streets (lanes, streets, avenues and one-way streets, and a motorway past the town where one fits) and zones, the town built from them, a household (one of the town's own or your own from **Creation**) and the home they move into: a house, or a flat over a shop or in a building of flats.
- **Live (L):** everyone in town works, makes friends, falls in love and grows older on their own, your household included, and gets about on foot, by bike or e-scooter, in the household's car or on a neighbour's lift, to work and to the town's places (the school, the café, the church and dozens more), each open in its own hours. Click a resident to see their needs and plans and to step in, or a building for its card (whose home it is or what the place is, and who is inside); leave the game alone and the camera follows what happens at home.
- **Build (B):** time stands still while you furnish (V), build walls, rooms, doors, windows and stairs (C), see how each room is doing (O) and shape the land (G).
- **A life:** 1000 jobs, 13 skills, a weekly planner (P), rent and bills, a garden to grow, and residents who can speak lines of their own (a voice model and a small language model, both run in the browser).

| Input | Action |
|---|---|
| Left-click | A resident: their panel · an object: what to do with it · a building: its card · the floor: walk there |
| Left- or middle-drag / right-drag / wheel | Rotate / pan / zoom (arrow keys and + / − too, once the view has the focus) |
| Space, 0–4 | Pause, game speed (4: super speed, 30×, 60× in quiet hours) |
| L / B | Live / Build |
| F · H · J · P · M | Follow · whole house · journal · planner · town map |
| Tab, double-click a card | Look at the next resident, follow one |
| Walk (resident panel) | Walk as them, seen from their eyes: W/S walk, Shift run, A/D turn, Q/E step aside (up and down stairs, sliding along walls), drag to look, F to use what's under the crosshair or talk to whoever is there (their socials, or Talk… to type to them; the language model answers), Esc to stop |
| E · Page Up/Down · Ctrl+Z/Y | Eyedropper · storeys · undo/redo (Build) |
| W | Walls up → cutaway → down |
| Esc | Step back, then the pause menu (save, load, settings) |

Everything else (jobs, skills, money, building, the garden, every control and the graphics settings) is in [docs/playing.md](docs/playing.md). [PLAN.md](PLAN.md) has the status, open points, known issues and architecture, [CHANGELOG.md](CHANGELOG.md) what each release brought, and [CLAUDE.md](CLAUDE.md) the short guide for contributors and coding agents (crates, commands, repo rules).

## Run it

Requirements: Rust through rustup (the version is pinned in `rust-toolchain.toml`: 1.100.0 with clippy, rustfmt and the `wasm32-unknown-unknown` target), `wasm-bindgen-cli` 0.2.130 (it must match the `wasm-bindgen` crate in `Cargo.lock`) and, for release builds, binaryen's native `wasm-opt` (`brew install binaryen`; CI uses `tools/ci-binaryen.sh`). Bun 1.4 runs the glTF validator (`web/package.json`'s one package); the browser benches (`cargo webbench`) need Chrome or Chrome for Testing (`CHROME=<executable>`).

```sh
rustup toolchain install       # in the repo: the pinned toolchain, as CI does
cargo install wasm-bindgen-cli --version 0.2.130
cargo fetch-voice && cargo fetch-llm   # the voice and language models (not in git)
cargo client-loader --dev     # the client's wasm into web/.rs (--dev: no fat LTO, no wasm-opt; drop it for release)
cargo assets                  # the compressed copies of the models and textures (again after new art; without them maps draw white)
cargo serve                   # http://localhost:5173/, with the isolation headers and the /__debug endpoints
```

`cargo fetch-voice` and `cargo fetch-llm` download the voice model (398 MB as published, its weights stored in 8 bits as 99 MB) and the language model (294 MB of weights as published, repacked to 228 MB without changing what it computes, stored gzipped as 196 MB) into `web/public/voice/` and `web/public/llm/`; `cargo ml-pack llm|tokenizer|tts` packs them for the client. Every file is pinned and checked by SHA-256, and files already there are kept.

| Command (repo root) | What it does |
|---|---|
| `cargo client-loader [--dev] [--bench]` | The client's six wasm modules (client, shell, service worker, audio engine, ML, sim worker) and their generated entries in `web/.rs/`; `--bench` keeps the bench hooks |
| `cargo serve [--dir <site>]` | The dev server: `web/.rs` and `web/public`, or a built site |
| `cargo site [--bench] [--dev]` | The site as Pages serves it, in `web/.site/` (below) |
| `cargo assets` | Build or update the compressed asset copies (`cargo site` does this too) |
| `cargo test -p sim-core` | The simulation's tests (`tools/ci-local.sh clients` runs the client crates') |
| `cargo test -p sound --release` | The sound crate's tests (each sound made and held to what it should be) |
| `cargo test -p voice --release` | The voice crate's tests (needs `cargo fetch-voice` for the dictionary) |
| `cargo sounds`, `cargo sounds-time` | Render every synthesised sound of the game to a WAV with its length, level, loudness and spectral centroid; time them (`crates/tools/README.md`) |

**The WASM packages are kept between checkouts.** `cargo client-loader` and `cargo site` go through `tools/wasm-cache.sh <pkg>`: a package is kept under `~/.cache/idyll-lives/wasm-pkg/<pkg>/<key>/`, its key a hash of what it is built from (its crates' git trees, the uncommitted changes and untracked files in them, the workspace's `Cargo.toml`, `Cargo.lock`, `.cargo/` and `rust-toolchain.toml`, the versions of rustc, wasm-bindgen and wasm-opt, the profile and features, and the script itself). A worktree whose crates match one built before copies it instead of building it; one that doesn't builds it in its own `target/` under the key's lock and keeps it. The newest 12 of each are kept. `LL_WASM_CACHE=0` builds without it, and CI (`$CI` set) does unless `LL_WASM_CACHE=1`.

**sccache for the tests and clippy (local, opt-in).** Cargo's test, clippy and tool builds can share compiled crates between worktrees through sccache (`brew install sccache`), not in `.cargo/config.toml` (CI's runners have none). Its base directories must name every worktree, so a crate's paths are the same in each; the server reads them when it starts:

```sh
export RUSTC_WRAPPER=sccache CARGO_INCREMENTAL=0
export SCCACHE_BASEDIRS=$(git worktree list --porcelain | sed -n 's/^worktree //p' | paste -sd: -)
sccache --stop-server; sccache --start-server   # again after adding a worktree
```

A fresh worktree's first `cargo test -p sim-core --no-run` then took 30 s instead of 69 s (2026-11-20, all 13 cacheable compiles hit; what is left is linking the test binaries, which sccache can't keep). Without the base directories sccache hits only the registry's crates (9 of 13) and saves nothing (65 s). It never helps the WASM packages: their final crate links, with fat LTO.

From the repo root: `cargo fmt --all` (CI checks the code is formatted) and `cargo clippy --workspace --all-targets -- -D warnings` (CI gates on it), `tools/ci-local.sh` (every CI step, before a push), the browser benches (`cargo webbench`, [tools/bench/README.md](tools/bench/README.md)) and `cargo release-version` (the version, see [Versions and releasing](#versions-and-releasing)).

**The site** (`cargo site`, what Pages publishes):
- the client's wasm in its release build (fat LTO, binaryen's `wasm-opt -O3`, no names), each module under its content hash;
- writes `bundle.json`: the content, house templates and asset manifests every start needs, in one file, the content hash of every data file and the build's hashed files. The files still ship one by one beside it;
- writes `THIRD-PARTY-LICENSES.txt` with the licences of the Rust crates in the wasm, the shipped font and the code ported into the game's own, and fails if one is missing;
- the data files in `assets/` and `content/` are asked for by a hash of their contents (`?h=<hash>`) and `bundle.json` by the build's id (`?v=<id>`), so a new release's data doesn't mix with files cached from the last one, and a file a release didn't change keeps its URL. `voice/` and `llm/` are pinned by SHA-256, and the pages themselves aren't versioned (Pages lets the browser keep them for 10 minutes).

**Hosting:** the game needs cross-origin isolation (the simulation's snapshots in shared memory, the threads). `cargo serve` sends `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`. GitHub Pages can't, so the page registers a service worker (`isolation-sw.js`, the `client-sw` crate, written by `cargo site`) that adds the headers, and the page loads once more under it. The worker also keeps the build's hashed files and the data files asked for by their hash, so returning players load them without asking the server again: in a cache every build shares, from which each build lets go of the files its `bundle.json` no longer lists, so a release downloads only what it changed. What is fetched by the build's id goes in a cache of the build's own, which a new build's worker deletes.

### URL options

| Option | What it does |
|---|---|
| `?quality=low\|medium\|high` | Overrides the graphics preset for this page |
| `?bench=village` | Bench builds only (`cargo client-loader --bench`, `cargo site --bench`): the rendering benchmark, with `&quality=`, `&hour=`, `&cam=orbit\|wide\|build\|dusk\|mirror\|mirror-still`, `&res=`, `&cap=`, `&diag=` and more (`crates/client/logic/src/bench_flags.rs`) |
| `?diag=…` | A comma list. `noshadows`, `noaa`, `nonature`, `nolamps`, `nomirrors`, `noglass`, `nonight` leave a feature out to measure what it costs; `freeze` stops time for screenshots; `albedo` and `normals` draw every lit surface as its base colour or world normal; `nosims` leaves the residents out; `linear` draws the light without tone mapping, exposure or grading; `shaders` logs every shader and pipeline compiled, with its material and phase |
| (any page) | Bench builds only (`cargo client-loader --bench`): console helpers `__controls`, `__world()`, `__sims()` (residents live: where, pose, what they use, needs), `__cars()` (the cars and work taxis as the newest snapshot shows them: where, which way, `kind` 0 a household's, 1 a taxi), `__lights()` (the traffic lights' heads), `__send(command)`, `__addFunds(n)`, `__camera(pose)`, `__showPlot(i)`, `__renderer` (its debug hooks), and `__crash('panic'\|'throw'\|'hang'\|'render')` to see how the game copes with a failure |
| `?seed=42` | The random seed of a new game |
| `?code=river-mhs-k2x9q` | The world code New game's step 1 opens with (a bare number: the land's seed) |
| `?look=soft\|classic` | Draws in that shading whatever the setting says |
| `?snapshot=0` | Turns off held frames: the menus' town, standing still, is otherwise drawn once and shown again until something in it changes |
| `?shadowrate=<Hz>` | How many times a second the sun's shadow map may be drawn again for the residents' poses (the preset's `shadowRate`; 0: on every change) |
| `?lightmix=sun,sky,env` | Bench builds only: scales the look's sun, sky fill and environment light (1 each), to compare one at a time |
| `?lot=1&state=<name>`, `?debugReport=<name>` | `cargo serve` only: starts in a game state written by the simulation's tests (`DUMP_STATES=1 cargo test`), or in a saved debug report |

The client also has pages of its own: `/?gallery=1` (every model) and, in a dev build, `/?dev=characters|clips|poses|previews` (the residents, their animations, portraits and catalog pictures). Their flags are in [tools/bench/README.md](tools/bench/README.md).

## Architecture

```
Main thread (client-shell)      Client worker (client)                 Sim worker (sim-worker)
┌──────────────────────────┐   ┌──────────────────────────────────┐   ┌──────────────────────────┐
│ DOM events, loading bar, │──►│ game: session, Build, menus      │──►│ sim-core                 │
│ the canvas, audio        │   │ ui: the interface, painted       │cmd│ fixed 20 Hz tick         │
│ worklet (audio-engine)   │   │ render: wgpu on WebGPU           │◄──│ snapshot (3 buffers, SAB)│
└──────────────────────────┘   └──────────────────────────────────┘   └──────────────────────────┘
                                 job workers (worldgen, sounds)        ML worker (client-ml)
```

**Module boundaries.** Each crate can be changed or replaced without touching the others.

| Crate | Owns | Must not |
|---|---|---|
| `crates/sim-core` | All game rules: needs, AI, pathfinding, town, social life, saves, geometry generation | Know about browsers, rendering or asset files |
| `crates/content-pack` | Merging the content files (`base.json` and its includes), for the simulation and the client's tests | Know about anything but JSON |
| `crates/sim-types` | The enums the content files and the wire carry, the same on both sides (a wall's axis, a road's kind, a pose), for the simulation and the client | Hold rules, or a shape whose numbers differ between the two |
| `crates/sim-worker` | The simulation's worker loop and its wire | Contain game logic |
| `crates/sound` | Every sound the game makes, synthesised (loops, music, birdsong, footsteps, blips, the rooms' reverb) | Know about the simulation or the page |
| `crates/voice` | The residents' voices: phonemes for mouth shapes and the sound shaped around the voice model | Know about the simulation or the page |
| `crates/client/base`, `logic`, `scene`, `worldgen`, `media` | The client's engine-free ground: exact maths, content and save shapes, scene logic (geometry, cameras, light, residents' behaviour), world generation, sound and voice rules | Touch the browser or the GPU |
| `crates/client/render` | Everything drawn, on wgpu (WebGPU in the browser; natively for tests and bakes) | Contain game rules; allocate per frame |
| `crates/client/ui` | The interface toolkit and the screens, painted by the renderer | Talk to the simulation directly |
| `crates/client/game`, `app` | The game layer and the client worker's entry (the only place that knows every module) | Grow logic that belongs in a module |
| `crates/client/web`, `shell`, `sw` | Every browser API (web-sys), the main thread's part, the service worker | Hold game logic |
| `crates/client/audio`, `audio-engine`, `ml` | The sound directors, the mixer in the audio worklet, the speech and language-model runtime | Know about the page |
| `crates/artkit`, `crates/art` | The item models: the kernel and the families that build them into `.glb` files and packs (`cargo art`) | Ship with the game (it reads only the files they write) |
| `crates/bench` | The browser benches (`cargo webbench`): Chromium driven over CDP through a bench build's hooks | Ship |
| `crates/tools`, `crates/dev` | The cargo aliases' tools (`crates/tools/README.md`): `ll-tools` runs the simulation's and the client's code; `ll-dev` holds the light ones (serve, site, client-loader, assets, pins, the release work) | Ship; `ll-dev`: build on the simulation or the client, so an edit there builds none of it again |

**Performance rules**
- The CPU runs the game; the GPU draws it. The client reads one snapshot per tick and draws the world live; the menus' town, standing still, isn't drawn again until something in it changes (held frames).
- Every model is drawn instanced, one draw call per finish group (1–3 for most objects, see [docs/design/objects.md](docs/design/objects.md)); residents are instanced too, posed from one texture of bone matrices of which only the changed rows are uploaded each frame.
- No allocations in the frame loop or the sim tick. The snapshot layout is defined once, in Rust.

Game space is left-handed (x east, y up, z north), as the simulation, the generators and the residents' files have it. Traffic keeps to the right as the game shows it: the right of going (x, z) is (z, -x) (sim-core `cars::right_of`); seen from above, x runs to the right and z up the screen, so the 2D maps (the town map; `cargo world-map`) draw z up the page, north up, flipping SVG's y (a map with z down the page shows the world mirrored, its cars seeming to keep left).

## Replacing art

All art is referenced by **key**, never by path:

- `web/public/content/base.json`: gameplay data. Objects name their model key (`"model": "model.fridge"`); needs name their icon key.
- `web/public/assets/manifest.json`: maps keys to files.

A model entry is its file, with what the game needs to know about it. Every object's model is a glTF generated in Rust (`crates/art`, `cargo art`), listed in a pack per family (`assets/packs/<family>/manifest.json`, all under the base manifest's `"packs"`): `materials` maps each material to one of the game's finishes, `paint` names the parts the player can colour, and `motions` the clips a use plays (here, shortened):

```json
"model.fridge": {
  "type": "model",
  "url": "../../models/kitchen/fridge.glb",
  "materials": { "body": { "finish": "material.finish.gloss" }, "chrome": { "finish": "material.finish.chrome" } },
  "motions": { "uses": { "fetch": "fridge_open", "frozenTreat": "freezer_open" }, "hold": 3.5 },
  "paint": [{ "material": "body", "label": "Body" }, { "material": "chrome", "label": "Handles" }]
}
```

A model file that fails to load is drawn as a stand-in box the size of the object, and tried again in the background.

To ship a whole art set without editing the base manifest, create a pack and list it under `"packs"`:

```json
// web/public/assets/packs/hd/manifest.json — keys here override the base manifest
{ "version": 1, "entries": { "icon.need.hunger": { "type": "icon", "url": "icons/hunger.png", "mode": "image" } } }
```

Model conventions: 1 unit = 1 metre, origin at the footprint centre on the floor, front facing +Z. How to build a new object (scale, budgets, finishes, export, checks): [docs/design/objects.md](docs/design/objects.md); the code and the commands: [crates/art/README.md](crates/art/README.md). Monochrome SVG icons are recoloured by the interface (`mode: "mask"`); use `mode: "image"` for full-colour art.

## Adding gameplay content

Everything gameplay-related is JSON in `web/public/content/`:

- `base.json`: needs, genders, traits, perks, objects, **social interactions** (requirements, success chances, outcomes, animation), emotions, feelings, bond presets, social rules, **careers** (levels, pay, hours, workdays, work effects), **daily schedule** windows, visit rules, starting funds, story-feed texts.
- `houses.json`: house layouts and the park, stamped onto town plots.

Add an object to `content/base.json` or one of the files it `include`s (the catalogue is in `furniture.json`, `garden.json`, `community.json`, `catalog2/` and `packs/`: footprint, interactions, need effects, model key) and its model key to the manifest; homes are furnished from `houses.json` and `housegen.json`, or bought in the game. (The starter lot the tests and the pack checker play on is `crates/sim-core/tests/starter_lot.json`.) Content is checked when it loads: a value that would break the game is refused with the file and id in the message. `cargo test` validates the shipped content (`crates/sim-core/tests/sim/shipped_content.rs`).

A production build serves the content from `bundle.json`, which wins over the loose files: to edit content inside a built site, rebuild it or delete `web/.site/bundle.json`.

Pack authors: see [docs/content-packs.md](docs/content-packs.md).

## Versions and releasing

The current version is **0.13.0**. One version number covers the whole game: `web/package.json` (shown in the main menu and Credits, with the commit it was built from), the Rust workspace in `Cargo.toml` and the workspace crates' entries in `Cargo.lock`. `cargo release-version` prints it and fails if they differ (CI checks this); `cargo release-version 0.3.0` sets all three. Each release is a git tag `vX.Y.Z` with notes in [CHANGELOG.md](CHANGELOG.md).

Saves have their own format version, `SAVE_VERSION` in `crates/sim-core/src/save/mod.rs`: 44, for the clock of 20 ticks a real second and 25 a game minute; 43 since 0.8.4, for one-way roads and the avenue, motorway and ramp kinds; 42 in 0.8.3, for the real town's flats and marked parking bays; 41, for the household's car that fits its best earner's job; 40, for the speed super speed drops back to; 39 in 0.8.1 and 0.8.2, for the town's backdrop, places and centres (38) and the porches (39); 37 in 0.8.0, for the traffic's own clock; 36 in 0.7.0, for its new clock of 60 ticks a real second and 75 a game minute; 35 in 0.6.0, 33 in 0.5.0 and 0.5.1, 32 in 0.3.1 to 0.4.2, 29 in 0.3.0, 23 in 0.2.0; 0.1.0 wrote 17. No save older than 44 opens (`OLDEST_SAVE_VERSION` in `crates/sim-core/src/save/mod.rs`): it is too old, and removed with a notice, as a damaged one is. Nothing is migrated: until 1.0 a change of format leaves the saves before it behind. A save from a newer version is kept and skipped, and one this version wrote but couldn't open is kept, marked in Load game, where it can be tried again.

**Releasing** (`.github/workflows/pages.yml`):
1. `cargo release-version <x.y.z>` (it updates `Cargo.lock` too, so no `cargo build` is needed), and a `## <x.y.z> — <date>` section in CHANGELOG.md, with the date set by hand. Commit both on `main`, and `git push origin main`: the dry run builds what GitHub has.
2. A dry run on `main`: `gh workflow run pages.yml --ref main -f deploy=false`. `gh run watch` needs the run's id: `gh run list --workflow pages.yml -L1 --json databaseId -q '.[0].databaseId'`, then `gh run watch <id> --exit-status`. It runs what only a release build checks (the version, the voice tests, `cargo site`, the wasm size budgets, a size check under 930 MiB) without publishing; the tests (clippy with `-D warnings`, the simulation, client and tools tests, tickbench, the clip check) are CI's, which ran on the push to `main`. It works on any branch, and `-f deploy=true` publishes once a CI run on that commit has passed. Run it on `main` just before tagging: the caches it saves there (the Rust build, voice and language models, assets) can be read by the tag's run.
3. Tag and push: `git tag -a v<x.y.z> -m "..."` and `git push origin v<x.y.z>`. The tag's run checks that the tag matches the version and that CHANGELOG.md has its heading, builds, waits for the tag's own CI run (every test, the generated worlds and the slow tests too) to pass, and publishes to GitHub Pages; if that CI run fails, nothing is published. Pushes to `main` alone don't publish. Watch it as in step 2 (`gh run list --workflow pages.yml --event push -L1 …`), and don't start other runs while it waits: GitHub keeps only one waiting run per concurrency group and cancels the older one.
4. Check the live site:
   - The menu shows the new version, and Credits "Version <x.y.z> (build <the tagged commit>)". 
   - F3 shows Shared memory: on, and a game runs.
   - The large files download in full, which only the live site can show: `llm/lfm2.5-350m/model.llpkz` returns 200 and is 196,186,712 bytes (gunzipped, its SHA-256 is `LLM_PACK_SHA256` in `crates/client/ml/src/service.rs`), and `voice/supertonic-3/tts.llpkz` is 101,606,148 bytes (`VOICE_PACK_SHA256`). Those are the only large files the client fetches; the packs' inputs (`model_q4.onnx_dataz`, the voice `.onnxz` files) are not on the site.
5. Publish the release notes: `gh release create v<x.y.z> --verify-tag --title "Idyll Lives <x.y.z>" --notes-file <the version's CHANGELOG section>`.

**If a release goes wrong,** fix forward, or redeploy the last good build (`gh workflow run pages.yml --ref <tag> -f deploy=true`). If the deploy step times out ("Timeout reached" after `syncing_files`), re-running it or redeploying the same tag can time out again, as on 2026-12-10: Pages names a deployment by its commit, so publish a new commit on `main` and move the tag onto it. 0.8.3 can't open 0.8.4's saves (format 43, for the roads' kinds), so it is one to go back to only with that in mind: it keeps them and lists only the saves it can open (0.8.4 opens none of 0.8.3's: they are too old, and removed with a notice). 0.8.2 can't open 0.8.3's saves (format 42, for the real town's flats and parking bays), so it is one to go back to only with that in mind: it keeps them and lists only the saves it can open (0.8.3 opens none of 0.8.2's: they are too old). 0.8.1 and 0.8.2 share save format 39, so 0.8.1 is a safe build to go back to (with 0.8.2's fix to the shadows on WebGPU undone). 0.8.0 can't open 0.8.1's saves (format 39, for the town's backdrop and the porches), so it is one to go back to only with that in mind: it keeps them and lists only the saves it can open. 0.7.0 can't open 0.8.0's saves (format 37, for the traffic's own clock), so it is one to go back to only with that in mind: it keeps them and lists only the saves it can open. 0.6.0 can't open 0.7.0's saves (format 36, for the new clock), so it is one to go back to only with that in mind: it keeps them and lists only the saves it can open. 0.5.1 can't open 0.6.0's saves (format 35), so it is one to go back to only with that in mind; 0.5.0 and 0.5.1 share save format 33, so 0.5.0 is a safe build to go back to; 0.4.2 can't open format 33, so it is one to go back to only with that in mind (0.3.1 to 0.4.2 share format 32); 0.3.0 can't open 0.3.1's saves (format 32), 0.2.0 can't open 0.3.0's (format 29), and v0.1.0 can't open 0.2.0's database (version 2): an older build keeps the newer saves and skips them, so it lists only the saves it can open. Nothing is lost; the saves come back with the newer build.

## Licence

Idyll Lives is free software, released under the [GNU General Public License v3.0 (or later)](LICENSE). You may use, study, share, and modify it; if you distribute Idyll Lives or a modified version, you must make the source available under the same licence. Third-party parts keep their own licences: the art listed in [`web/public/assets/CREDITS.md`](web/public/assets/CREDITS.md) is CC0, the voice model (Supertone's Supertonic 3) is under the BigScience OpenRAIL-M licence (with its use restrictions), the dictionary is Apache-2.0, and the optional language model for residents' lines (Liquid AI's LFM2.5 350M) is under the LFM Open License v1.0 (all listed there). Every production build also writes `THIRD-PARTY-LICENSES.txt` with the licence texts of the code it ships (the Rust crates in the WASM, the Inter font) and of the code adapted into the game's own (TalkingHead's expressions); the in-game Credits link both.
