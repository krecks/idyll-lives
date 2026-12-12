# Idyll Lives

A home-building life sim in the browser: you build and furnish a home, and its residents live in it on their own in a
living town. All Rust compiled to WebAssembly (simulation, wgpu renderer on WebGPU, own interface); desktop only.

Start with [README.md](README.md) (run it, architecture, crate boundaries), [PLAN.md](PLAN.md) (status, open points)
and [docs/playing.md](docs/playing.md) (what the game does).

## Crates

- `crates/sim-core` — all game rules: needs, AI, pathfinding, town, traffic, social life, saves, geometry. No browser.
- `crates/sim-worker` — sim-core in its web worker at 20 steps/s, the shared snapshot and the wire.
- `crates/sound` — every sound, synthesised. `crates/voice` — phonemes and voice shaping for residents' speech.
- `crates/client/base` · `logic` · `scene` · `worldgen` · `media` — the client's engine-free ground: maths, content and
  save shapes, scene logic, world generation, sound and voice rules.
- `crates/client/render` — everything drawn, on wgpu (WebGPU in the browser; natively for tests and bakes).
- `crates/client/ui` — the interface toolkit and screens, painted by the renderer.
- `crates/client/game` · `app` — the game layer (session, Build, menus) and the client worker's entry (bench, dev, hooks).
- `crates/client/web` · `shell` · `sw` — browser APIs (web-sys), the main-thread shell, the service worker.
- `crates/client/audio` · `audio-engine` · `ml` — sound directors, the audio-worklet mixer, speech and language model.
- `crates/artkit` · `crates/art` (+ `art-nature`, `-outside`, `-packs`, `-rooms`, `-things`, `-wet`) — the item models,
  built in code into `.glb` files and packs (`cargo art`; guide in `crates/art/README.md`).
- `crates/content-pack` — the content files' merge (`sim_core::pack`), apart so client tests need no sim-core.
- `crates/sim-types` — the enums the content files and the wire carry, written once for sim-core and the client.
- `crates/tools` (`ll-tools`) — the repo's tools behind the cargo aliases in `.cargo/config.toml` (`crates/tools/README.md`)
  that run sim or client code. `crates/dev` (`ll-dev`) — the light ones on neither: serve, site, client-loader, assets,
  pins, release-version, licenses, fetch-voice, fetch-llm (a sim or client edit rebuilds none of them). `crates/bench`
  (`ll-bench`) — the browser benches, `cargo webbench` over CDP (`tools/bench/README.md`).
- `web/public/content` (gameplay JSON) and `web/public/assets` (manifest, models, packs); `tools/` holds CI, pin, bench
  and art-gate scripts.

## Commands (repo root)

```sh
cargo client-loader --dev          # the client's wasm into web/.rs, fast (no fat LTO, no wasm-opt); drop --dev for release, --bench for bench hooks
cargo assets                       # the models' and textures' compressed copies (after new art; else maps draw white)
cargo serve                        # dev server at http://localhost:5173/ with the isolation headers
cargo site [--bench]               # the site as Pages serves it, in web/.site
cargo nextest run -p <crate>       # tests of the crates you touched (cargo test --doc for doctests)
BLESS=1 cargo nextest run -p <crate>   # re-record its goldens from the code after an intended change; review the diff
cargo clippy --workspace --all-targets -- -D warnings   # CI gates on it; cargo fmt --all too
cargo pins                         # check the pinned files (tools/pins/pins.json) are unchanged
cargo nextest run --cargo-profile tools -p ll-tools -p ll-dev   # the tools' tests, in the profile the aliases use
tools/ci-local.sh --quick          # pins fmt clippy sim clients clips; no argument: every CI step (~20 min)
tools/worktree-new.sh <branch> [<base>]   # a worktree in ../idyll-lives-worktrees, target/ seeded
tools/no-index.sh                  # macOS: keep Spotlight out of the build folders (after a fresh clone)
```

Iterate with `--dev` builds and `-p <crate>` tests; run release builds, the full test sets and workspace clippy once at
the end.

## Rules

- Work in a worktree under `../idyll-lives-worktrees/<branch>` (`tools/worktree-new.sh`), never in the main checkout.
- Never `git stash`: the stash is shared by every worktree.
- No Claude or AI attribution in commits or pull requests (no `Co-Authored-By`, no "Generated with").
- Update the docs a change touches (README, PLAN, crate READMEs, `docs/`) in the same commits; CHANGELOG.md at merges.
- Comments say why, in the code's own terms. No references to deleted TypeScript files, plan-row ids or work-package
  names.
- Saves: breaking sample saves is fine; bump `SAVE_VERSION` (`crates/sim-core/src/save/mod.rs`) when the format changes.
- Measure CPU work in instructions retired, not time: compare builds and judge a change by the counts (the big-world
  benchmark's `step instructions`, `INS_TOP=<n>`; `proc_pid_rusage` on macOS), which a loaded machine doesn't move
  (0.2 %) while its milliseconds swing 4×. Time only what only the wall clock shows: frame pacing and GPU time in the
  browser benches, loading.
