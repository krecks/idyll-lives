# The repo's tools

One binary each, under `src/bin/`, run through the cargo aliases in
[`.cargo/config.toml`](../../.cargo/config.toml). None of them is shipped: the game is `crates/sim-core`
(and `crates/voice`), and these build, fetch, check and release what surrounds it. Their Python and
JavaScript predecessors are gone; `tools/` keeps only what needs Playwright or the
browser's own runtime (see [What is still not Rust](#what-is-still-not-rust)).

Every tool's `src/<name>.rs` opens with what it does and its arguments; this page is the map.

| Alias | Does |
|---|---|
| `cargo assets` | Compressed copies of the game's assets for the production build, which runs it (was `tools/assets/optimize.mjs`): textures to KTX2 (Basis Universal ETC1S, with mipmaps), models quantised and meshopt-compressed, the residents' binaries gzipped, kept by content hash in `web/.assets/cache`. `--force`, `--jobs N`, `--verbose`; `cargo assets check [--against <dir>]` reads every copy back and compares it with its source. |
| `cargo art` | Builds the families of models and checks what they wrote. Its binary is `crates/art` (`ll-art`), which builds every family on the kernel (`crates/artkit`); `art.rs` here reads the content and the manifests and writes each family's pack and `centres.json`. `--all`, `--only id`, `--no-pack`, `--out dir`, `--check`, `--centres`, and `--preview [--sheet]`, which draws the models with `artkit`'s rasteriser (`checkglb/preview.rs` writes them). The guide: [crates/art/README.md](../art/README.md). |
| `cargo characters` | The residents generator: rig, body, face, hair and clothes from code, plus its checks (was `tools/characters/prim/`). |
| `cargo check-chunks` | Checks that what the renderer patches or reads inside PlayCanvas is still there, in the release build the game imports: the anchors and private names listed in `tools/render/chunks.json` (was `tools/render/check_chunks.ts`; `bun run check:chunks` runs it). |
| `cargo check-glb` | The gate for the game's glTF models: reads every `.glb` a model entry uses and checks what the game needs of it. `--validate`, `--preview`, `--update-baseline`, `--against <rev\|dir>` (whether a build is another's); `--built <dir>`: the same rules over what the game builds as it runs (houses, the street, the lots' buildings closed), from the samples `tools/built/dump.ts` writes. |
| `cargo world-sample` | Sample worlds of every place made as a new game makes them (was `tools/worlds/sample.ts`): the land, the town on it, the neighbours, a player household moving in; writes their town files for the simulation's `generated_worlds` checks, and checks each layout, the neighbours' savings, the file's size, the time and the land's slopes. The same arguments make the same files, byte for byte. `[worlds.json] [per kind] [--kinds a,b] [--options town=city,...] [--no-extremes] [--seed-base n] [--no-timing] [--tier full\|half\|near]`. |
| `cargo house-sample` | Houses made with the shipped config and content, furnished for a few households in turn and checked, then flats and places with storeys (was `tools/housegen/sample.ts`): `[out.json] [houses per lot size] [buildings of flats] [--no-timing]`; the simulation's `generated_houses` checks read the file. |
| `cargo state` (feature `game`: `cargo run -p ll-tools --features game --bin state`) | A game state without a browser (was `tools/bench/state.mjs`, `lib/stateMake.mjs`): `--code` (the new game a world's code starts) and `--scene` (scene.mjs's recipes) to an exact tick, as a save. |
| `cargo simtick` | The sim's speed without a browser (was `tools/bench/simtick.mjs`): a sample world ticked step by step as the worker does, one line of ticks a second, the slowest hour, a step's p99. |
| `cargo sounds`, `cargo sounds-time` | The sounds as the game plays them, listened to and timed (was `tools/audio/listen.ts`, `time.ts`): 116 WAVs and an `index.md`; the synthesis times. |
| `cargo check-clips` | Every resident clip on both bodies at every life stage (was `tools/characters/check_clips.ts`, `bun run check:clips`): NaNs, seams, sliding feet, lengths, seats, lying, and, on the residents' own runtime (`transitions.rs`: `client-scene`'s `Characters` over a view that draws nothing), how far a foot travels over a start and a stop. `[rig.json] [--body male\|female\|all] [--stage <stage>[,..]\|all] [--update-baseline] [--reach]`; known failures in `tools/characters/clip-baseline.json`. |
| `cargo blend-analysis` | Exploratory numbers on the crossfades the runtime starts (was `tools/characters/blend_analysis.ts`): handoff widths, baked pelvis yaw, the pop of an interrupted fade, nlerp against slerp, and the feet's travel table. |
| `cargo built-dump <dir>` | The built world's samples (was `tools/built/{dump,samples,glb}.ts`): houses near, as neighbours, far and as the town view's box, the lots' buildings closed, a street, fences and cars, made by `client-scene`'s mesh builders and written as a `.glb` each with `built.json`, for `cargo check-glb --built <dir>`. |
| `cargo content` | Moves catalog items into the Validate category and back (was `tools/content/validate.py`). |
| `cargo decoders` | Refreshes `web/public/decoders/basis/`, PlayCanvas's Basis transcoder, which the cross-origin isolated page can't fetch from a CDN (was `tools/assets/decoders.mjs`). |
| `cargo envconv` | The sky's lighting: downloads Poly Haven's CC0 HDRI "Belfast Open Field" (1k, pinned by its SHA-256) into `web/.assets/env/` and makes `web/public/assets/env/belfast_open_field.pcenv` of it (cube faces turned and mirrored into the PlayCanvas renderer's space, and the ambient as spherical harmonics, both as the game's look was calibrated on them). The output is committed; run it when the conversion changes. |
| `cargo fetch-voice` | The voice model and the pronunciation dictionary into `web/public/voice/` (was `tools/voice/fetch.mjs`, `fp16.mjs`). |
| `cargo fetch-llm` | The language model into `web/public/llm/`, repacked smaller without changing what it computes (`llmslim.rs`; was `tools/llm/fetch.mjs`). |
| `cargo review` | The authenticity review's first pass over every buyable object: `sizes`, `uses`; and `colours`, every model's colours against what real surfaces reflect (2 % to 80 % of the light, a metal at least 45 %; glass left out): a report of those outside; `facets`, `edges`, `texels`, reports over every model. |
| `cargo tex` | The texture scripts: `clouds`, `synth` (every surface map, generated in code), `materials` (was `tools/art/*.py`), `leafcards` (the trees' leaf-card atlas, drawn on `artkit`; was a Blender script). |
| `cargo pins` | Accepted parts of the game held by their SHA-256 (`tools/pins/pins.json`: a file, a marked region or an `export const`), so work on something else can't change them by the way (was `tools/pins/check.ts`). `--list`, `--update`, `--add`. |
| `cargo shots` | Numbers from the bench's pictures: `stats` (brightness, clipping, saturation, how much is one tone, contrast at four sizes), `steady` (how much a picture changes when the camera moves a quarter of a pixel), `compare` (how many pixels differ between two shot folders, with pictures of where; `render.mjs --compare` runs it) and `sheet` (pictures of the same name from several folders tiled side by side under their names; `looks.mjs` and `play.mjs` run it). Was `tools/bench/stats.mjs`, part of `render.mjs` and `sheet.mjs` on sharp. |
| `cargo world-map` | Draws the sample worlds (`tools/worlds/sample.ts`'s output) from above, north up as the game shows them, an SVG each and an index page: an avenue with its median, a one-way road with arrows the way cars go. (`tools/worlds/map.ts` still gives how often the motorway fits, and `--spots` for `tools/bench/roadShots.mjs`.) |
| `cargo release-version` | One version for the whole game. Prints it and fails if `web/package.json`, `Cargo.toml` and `Cargo.lock` differ (CI runs this); with an argument, sets all of them. Not `cargo version`: that is cargo's own. |
| `cargo licenses` | `dist/THIRD-PARTY-LICENSES.txt`, written by production builds (`web/vite.config.ts`). |
| `cargo wasm-opt` | Optimises the simulation's and the voice's WebAssembly for release, with the pinned binaryen. |

The release tools and the three fetchers are unoptimised aliases (no `--profile tools`): they wait on
the network or on binaryen, so an optimised build would only cost minutes of compiling. The rest, and
the tests (`cargo test -p ll-tools --profile tools`), are built in the `tools` profile (the workspace
`Cargo.toml`), as the character build is slow otherwise: release's optimisations without its fat LTO,
so a change here builds again in seconds, with the same outputs to the byte.

## Release

How to make a release is in the [README](../../README.md#versions-and-releasing): the version and the
CHANGELOG section (its date set by hand), `git push origin main`, the dry run (watched by its run id),
the tag, the live checks of the large files, and `gh release create … --verify-tag`. The workflow is
`.github/workflows/pages.yml`. If a release goes wrong, fix forward or redeploy the last good build;
which builds open which saves is in the README's "If a release goes wrong" (0.6.0 and 0.7.0 share
save format 35, 0.5.x can't open it).

What each release tool does, in more words than the table above:

- **`cargo release-version`** — one version for the whole game: `web/package.json` (shown in the menu
  and Credits), the Rust workspace in `Cargo.toml`, and the five workspace crates' entries in
  `Cargo.lock`. It prints it and fails if they differ (CI runs this; with `--locked` everywhere, a
  stale lock would fail the build anyway). `cargo release-version 0.3.0` sets all of them.
- **`cargo wasm-opt`** — binaryen's `wasm-opt -O3` (the exact-pinned `binaryen` devDependency), the
  name and producers sections stripped (`--names` keeps the name section, for CI's crash-stack
  artifact). The features are passed explicitly; never `-tnh` or `-iit`, because with
  `panic = "abort"` every panic is a trap. The production build runs it on the built files
  (`vite.config.ts`, the `release-wasm` plugin), about a minute the first time and then cached in
  `web/.assets/wasm-opt/`; the dev server keeps the WASM with its names.
- **`cargo licenses`** — `dist/THIRD-PARTY-LICENSES.txt` in production builds: the npm packages found
  in the bundles (the page's and every worker's), the Rust crates in the wasm modules (the TypeScript client's three and the Rust client's five, the carried `patches/wgpu` included; `cargo metadata
  --locked --offline`), files shipped as they are (Inter), the texts kept in [`texts/`](texts/) (the
  Basis Universal transcoder's, shipped as a file; Babylon.js's licence and notice, for the parts of
  the renderer ported from it, each of which says so in a header; TalkingHead's, whose expressions
  are adapted in code) and the licences of the voice model, the dictionary and the language model,
  each text once. The build fails if a licence text is missing; its test checks the kept texts and
  that the files with Babylon.js code and their headers match its list (`BABYLON_PORTED`).

Numbers to know:
- `cargo assets`: on an M3 Pro every copy from nothing takes about 23 s (863 files: 61 textures, 778 models, 24
  residents' binaries; the textures are nearly all of it), and nothing when nothing changed. Two of its crates
  are C++ underneath (`basisu_c_sys`: Basis Universal's encoder, with bindings made by `bindgen`, so it needs
  libclang; `meshopt`: meshoptimizer): about two minutes more for a build of the tools from cold. Against the
  JavaScript tool it replaced (2026-11-13, both read back by `cargo assets check --against`): the same
  2,190,603 triangles, each within the same 0.29 mm of its source at most; models 0.9 % larger (42.8 MB),
  textures the same size (5.41 MB) with the colour and normal maps' levels the same to 0.2 of 255 on average;
  the packed occlusion and roughness maps' smaller levels are averaged as the data they are (the JavaScript
  tool averaged them as colours: up to 15 of 255 off their source's mean, now up to 4).
  Normal maps as UASTC with zstd were tried and not taken (2026-11-13): 7 dB nearer their sources (brick's
  1024 px map 32.4 to 39.3 dB), the textures 13.2 MB where they are 5.2, and in production builds of both, at
  the close camera (6 m) and the play camera, enlarged twofold side by side, the stone, the boards and the lawn
  could not be told apart: the maps' texels are under a pixel there. Worth trying again only for a view that
  comes closer than 6 m.
- `wasm-opt`: on an M3 Pro, the simulation's WASM took 48–55 s from cold and the voice's 3 s. Expect
  1.5–3 minutes on a CI runner from cold; CI keeps `web/.assets/wasm-opt/` between runs
  (`actions/cache`), so an unchanged WASM is instant. It made the two files 620 KB smaller raw and
  44 KB smaller gzipped, with no change in speed.
- The site (`web/dist`) was 489 MB in the first CI dry run (assets 56 MB, voice 181 MB, language
  model 248 MB; the largest file the language model's weights, 255,530,880 bytes). CI fails over
  900 MB, below Pages' limit of 1 GB.
- The live checks after a release: `llm/lfm2.5-350m/model_q4.onnx_dataz` is 195,523,654 bytes and
  `voice/supertonic-3/vector_estimator.onnxz` 55,258,368 bytes. (Both are gzipped by Rust's
  `flate2`, whose output is a little smaller than Node's zlib was, and the same on every platform.)

CI keeps a WASM with function names as an artifact (`wasm-with-names-<commit>`) for 90 days: the
site's own optimisations with the name section kept (`cargo wasm-opt --names`), so its function
numbers match a crash stack from the site.

## What is still not Rust

| Tool | Why |
|---|---|
| `tools/voice/check.mjs`, `tools/llm/check.mjs`, `devices.mjs` (and the `engine.mjs` they share) | They run the models the way the browser does: ONNX Runtime Web, plus the worker's own `web/src/voice/supertonic.ts` and `voices.ts`. Porting them means an ONNX runtime in Rust (`ort` or `tract`) and `supertonic.ts` in Rust. |
| `tools/bench/*.mjs` | Playwright: they drive a real browser and time the render. What they do with the pictures afterwards is `cargo shots`. |
| `tools/art/validate.ts` | It runs the Khronos glTF validator (`cargo check-glb --validate`), which is a JavaScript package. |
| `tools/ci-changes.sh` | CI's `changes` job checks out only this script and installs no Rust, and every job waits on it. |
| `tools/ci-local.sh`, `tools/bench/tiers.sh` | A few lines of shell each, running cargo and Bun. |
| `tools/ci-wasm-size.sh`, `tools/ci-binaryen.sh` | A few lines of shell each: gzip and `wc` over the Rust client's wasm modules against their budgets (`tools/wasm-size-baseline.txt`), and the download of a pinned native `wasm-opt` on a CI runner. |
