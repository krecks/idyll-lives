# Critique: can the plan be executed as written?

Lens: whether wave 0 and the packages can actually be run. Checked by script against `web/src` (imports used inside each
unit's line ranges, references between slices of split files, layer numbers, file ownership) and by reading the skeleton.
`cargo check` was **not** run (no builds while the bench runs). Read statically, the skeleton holds up: 119 unit files
plus `js.rs`, the `pub mod` lines match the files one for one, no two units write the same file, `Cargo.lock` resolves,
every TS path and line range exists, and the layer column agrees with `depends_on`. The problems are in what
`depends_on` leaves out.

Most important first.

## 1. Owner rules broken (RUST-PLAN §1.5, §5 GATE-3, §8.2, §9 OD-4/OD-10, X-02, risk 5)

| Where | Wrong | Fix |
|---|---|---|
| §5 "No-go: onnxruntime-web stays", §8.2 GATE-3 "If no", OD-4, risk 5, X-02 "onnxruntime-web (on a GATE-3 go)" | The final scope says the gate only steers kernel work and never keeps a JS library. | GATE-3's "if no" becomes "more kernel work (ML-01b: fused kernels, subgroup ops, f16), measured again". Delete OD-4. X-02 removes ORT unconditionally. Name the tokenizer: the `tokenizers` crate (with `unstable_wasm`, fancy-regex) or our own BPE, chosen in ML-03 by size. |
| §1.5 "JS that stays": `isolation-sw.js` (136 hand-written lines with logic), the inline `fetch` of `bundle.json` in `web/rs/index.html`, the ~20-line `AudioWorkletProcessor` class, the worker bootstrap lines | All hand-written JS, and the row says "nothing with logic", which is false for the service worker and the loader. | Move the `bundle.json` and sky-file fetch and the loading bar into `client-shell`, so the page holds only the generated `init()` call. Have `cargo site` (T-02) generate the worklet class and the worker bootstraps from templates, so they count as generated glue. For the service worker, either build it from Rust (a wasm-bindgen module worker) or add an owner decision "OD-17: isolation-sw.js kept as the browser-forced exception". No silent exception. |
| OD-10 recommends keeping `basis.wasm` (C++ plus its emscripten JS glue) | Neither Rust nor generated glue. | Recommend a Rust ETC1S transcoder, or shipping GPU-ready BC/ASTC blocks, measured in R-04. `basis.wasm` may serve only as a temporary M0 crutch with a named removal package. |
| `tools/bench/*.mjs` stay JS | The owner requires the harness, but the plan never says it is the exception. | One line in §1.5: the Playwright harness stays JS by the owner's rule (it drives both clients). |

## 2. Hidden dependency cycles in wave 0 (wave0.md tables)

These are not visible in `depends_on`, but a Haiku agent will hit them and, by the "Missing thing" rule, stop.

| Unit | Needs | Why it is a cycle | Fix |
|---|---|---|---|
| W0-006 `protocol_ui` | `Routine`, `PlanView` (protocol.ts:172, :253, inside W0-007's range 1-272) | W0-007 depends on W0-006. `SimView.plan` and `UiUpdate.routines` use them. | Move the routine/goal/plan view types (protocol.ts ~140-272) into W0-006, or into a new unit at layer 3 that both depend on. |
| W0-034 `housegen_types` | `FlooringSpec` (floorings.ts:17), `PavingSpec` (pathLooks.ts:15) | W0-047 depends on W0-034. | Declare both specs in W0-034, and have W0-047 `pub use` them. |
| W0-019 `render_types` (client-base) | `UseKind` (game/uses.ts, W0-041 in client-worldgen), used at types.ts:479 | client-worldgen depends on client-base: a crate cycle. | Define `UseKind` in client-base (W0-019 or `protocol_town`), and have W0-041 re-export it. |
| W0-100 `llm_chat` (layer 0) | `GenParams` (llm/generate.ts, W0-101, layer 2), used in models.ts:42-46 | Lower layer needs a higher one. | Declare `GenParams` in W0-100, and have W0-101 import it from there. |

## 3. Missing or impossible dependencies (wave0.md tables)

| Unit | Uses inside its range | Fix |
|---|---|---|
| W0-005, W0-008 | `SnapshotLayout` (W0-010) | Add W0-010 to `depends_on` (layer 0: no layer change). |
| W0-043 `wealth` | `Content` (the index, W0-015) via `wealth.ts:8`; its test calls `loadContent` | Add W0-015 (layer 2 → 3). |
| W0-019 | `AssetRegistry`, `Content` in `RendererDeps` (:195) | Leave `RendererDeps` out ("data types only") or add W0-015 and W0-018. |
| W0-035 `town_types` | `open?: OpenWorldDraft` (town.ts:234). That is macro.ts:59+, a type tree (TownArea, WorldZone, ParkingBay, CarPark, TownPlace, Centre...) nobody ports in wave 0. | Add a unit "macro.ts interfaces" before W0-035, or allow `open: Option<serde_json::Value>` with `// shape: macro.ts:59` and say so in the notes. |
| W0-108 `walk_rules` | `whereIs(bridge: SimBridge, ...)` (walk.ts:42) reads the snapshot through the bridge | Note: `where_is(snap: &[f32], layout: &SnapshotLayout, id)`; add W0-010. Range 13-69 also holds `WalkDeps` (bridge, renderer): say "not ported". |
| W0-094 `footstep_rules` | Range 29-63 includes `interface Voice { placed: Placed; gain: GainNode }` | Range 29-56. |
| W0-116 `land_tools` | `toLocaleString('en-US')` (landTools.ts:198) with no note | See §5 (`js::group_en_us`), or depend on W0-112. |

## 4. Tests that need the real merged content cannot build outside client-base

`sim-core` (for `pack::merge_named`) is a dev-dependency of client-base only, and a `#[cfg(test)]` helper in W0-015 is not
visible from other crates. These tests call `loadContent`: `wealth` (W0-043, worldgen), `floorings` (W0-047,
worldgen), `catalog` (W0-115, logic), `footsteps` (W0-094, media). Haiku may not edit a `Cargo.toml`.

Fix, in the skeleton before wave 0: add `sim-core` as a dev-dependency of worldgen, scene, media and logic, and have
W0-015 export `pub fn merged_content_for_tests() -> Content` behind a `test-content` feature. Also expect almost none of
the `floorings` cases to port (they call `generateWorld`): mark W0-047 golden-only.

## 5. `client_base::js` lacks helpers the units need (wave0.md porting rules, skeleton)

| JS | Used by | Fix (write it in the skeleton, not per unit) |
|---|---|---|
| `toFixed(n)` | W0-072 vertex keys (modelParts.ts:580), W0-115 (catalog.ts:227) | `js::to_fixed`. Rust's `{:.4}` breaks exact ties to even, but JS takes the larger; 0.03125 is a real tie at 4 digits. |
| `toLocaleString('en-US')`, `Intl.NumberFormat` | W0-116, W0-112 | `js::group_en_us`. |
| `JSON.stringify` feeding a hash | W0-041 `layoutHash` (uses.ts:158: roads, greens, areas) | serde_json writes `1.0`, JS writes `1`; JS also keeps the objects' insertion order. Either add `js::stringify(&Value)` now (number_to_string, JS escaping), or move `layoutHash` to G-01, which brings the JSON writer. As it stands, the unit cannot pass a golden. |
| `parseInt(x, 36)`, `toString(36)` | W0-049 | Fine as "by hand", but put it in `js` so W0-012 or G-06 (`uid` uses `toString(36)`) reuse it. |

## 6. Golden values from `bun -e` are a trap in three places (wave0.md "Golden tests", "Math.sin... → libm")

| Problem | Fix |
|---|---|
| Bun runs JavaScriptCore, not V8. Its non-pmath `Math.*` comes from the platform libm. The `libm` crate is musl, and musl's exp/log/pow are not fdlibm. So "libm:: is what V8 gives" is wrong, and exact goldens on non-pmath maths will flake. | The rule becomes: bit-exact goldens only where the TS uses pmath or plain arithmetic; non-pmath transcendentals are compared within ulps. W0-078 lawn ("bytes must equal") uses `Math.hypot` (lawn.ts:268), so allow ±1 there or route it through pmath. |
| `settings/settings.svelte.ts` runs `$state(load())`, `$effect.root` and `localStorage` at import, so `bun -e` throws (the tests use `mock.module`). W0-022's goldens cannot be made. | Give the exact command in the note: a preload that defines `$state = x => x`, `$effect = Object.assign(() => {}, { root() {} })` and a `localStorage` stub. Or have the W0-M owner make the goldens. |
| Goldens taken from a port and not from the TS (risk 7) cannot be told apart in review. | The "Done" report pastes the `bun -e` command and its output hash. W0-M re-runs one command per unit. |

## 7. A wire-type trap the notes miss (W0-006, W0-105)

`SimPatch` (protocol.ts:1190) maps every `SimView` field to `T | null` and optional. There, `null` means "cleared" and
a missing field means "unchanged". With a plain `Option<T>`, Haiku will merge the two, and the change-only HUD (W0-105)
will stop clearing fields. Fix: the notes require `Option<Option<T>>` with a `deserialize_with` that tells `null` from
missing. Write that helper once in `js.rs` or `protocol_build`.

## 8. Wave-0 orchestration gaps (wave0.md "How a unit is done", RUST-PLAN §8.4)

| Gap | Fix |
|---|---|
| Nothing says which units go to which of `w0/a`..`w0/d`. | Assign by table: a = base, b = worldgen, c = scene, d = media + logic. Merge into `w0/merge` after each layer, then every branch fast-forwards. |
| No git rules for the Haiku agent: who commits, the message, no `git stash`, no attribution, no `git add -A` (it would sweep in another unit's file). | Add a "Commit" row: `git add <own file>` only, message `w0(<id>): port <ts file>`, no attribution, never stash. |
| A unit that fails its tests, merged with its layer, breaks `cargo test -p` for every later unit in that crate. | A failed unit leaves its file as the one-line `//!` stub and is not merged. The merge gate is `cargo test -p <crate>` on the merged branch. |
| `cargo clippy --lib` does not lint `#[cfg(test)]` code, so W0-M inherits every test warning. | `cargo clippy -p <crate> --lib --tests -- -D warnings`. |
| `cargo fmt -p <crate>` can reformat other units' files, against "write only your own file". | `rustfmt --edition 2024 <own file>`. |
| Risk 11 suggests one shared `CARGO_TARGET_DIR`. Four agents on one target dir wait on cargo's build lock, which removes the parallelism. | One target dir per `w0/*` worktree (4 dirs, deleted at the end of W0), or accept the lock and say so. |
| The §8.4 note on "unused dependency warnings (cargo's manifest lint)" | No such default lint; harmless but misleading. Delete it. |
| W0-001 `pmath` (bit-exact msun port, root of ~60 units) and the 600-700-line L units (W0-029, W0-033, W0-064, W0-067, W0-079) sit on the critical path. | Give W0-001 to Sonnet from the start. Each failed L costs a whole layer round for everything above it. |

## 9. Package file ownership overlaps (RUST-PLAN §8.3)

| Overlap | Fix |
|---|---|
| Every package that adds a module edits the same `lib.rs` (client-web: A-02, A-03, A-04, A-05, A-06, AU-01, which run in parallel per §8.4; client-render: R-01..R-21; client-shell), the crate `Cargo.toml`s, the root `members`, and `Cargo.lock`. | Do as wave 0 does: A-01 creates every new crate (render, ui, game, audio, audio-engine, ml, web, app, shell, sim-worker) with every planned module as a `//!` stub and every planned dependency. After that, packages never touch `lib.rs`, `Cargo.toml` or `members`. Adding a dependency later goes through one owner (W0-M, later T-05), and `Cargo.lock` is regenerated at merges. |
| A-02 owns `client-shell/src/*`, but D-01 (`hooks.rs`), U-01 (`mirror.rs`, `textfield.rs`) and U-06 (`crash.rs`) own files inside it. | A-02 owns `client-shell/src/{lib,events,channel}.rs` only. |
| The paths `client/src/main.rs`, `client/src/job_main.rs`, `client/src/bench/*`, `client/src/hooks/*` point to no crate (the crate is `crates/client/app`), and a cdylib has `lib.rs`. | Write `crates/client/app/src/...`. |
| `model_files.rs` belongs to R-04, but S-02's title and acceptance (`modelFiles`) claim it. "Template cache" is in S-02's title and in S-12's files. | One owner each: model files to R-04, template cache to S-12. Remove them from S-02's title. |
| GATE results: U-01 writes `render-plan/gates.md`, and ML-01, AU-01 and GATE-1 would write there or into RUST-PLAN §5 at the same time. Every package also "updates the markdown it touches", which means RUST-PLAN.md, edited in parallel. | One file per gate (`render-plan/gate-1.md`..`gate-4.md`). Packages record changed decisions in their own `render-plan/notes/<id>.md`; RUST-PLAN.md is edited only at milestone merges. |

## 10. M0 is not small (RUST-PLAN §8.1, §8.4)

M0 holds about 16 packages, five of them L (A-03, R-02, R-04, H-01, U-01, ML-01). It waits on W0 layers 0-5 (83 units), and
"done" requires all four gates. Two of those (GATE-3 models, GATE-4 audio) have nothing to do with proving the
client/renderer architecture.

| Fix | Why |
|---|---|
| M0 = A-01, A-02, A-03, R-01, R-02, R-03, a cut R-04 (only the models and textures of the M0 lot) and a cut R-05; H-01 cut to "lit, Soft only, by eye"; D-01, T-01. Done when `render.mjs --client rs` and `steps.mjs --client rs` return rows, plus GATE-1. | Proves threads, sim link, GPU-driven core and bench parity. |
| GATE-2/3/4 (U-01, ML-01, AU-01) become spikes in parallel, due before P3 starts, not M0 blockers. Matching the H-01 reference shots moves to P1. | Keeps the critical path to the renderer. |
| A-03 consumes "W0 layer 5" before W0-M has reviewed it (risk 7). | Add W0-M1: an early Opus review of W0-003..010 (protocol, snapshot) as soon as layer 5 lands, or give those 7 units to Sonnet. |
| §8.4 and §8.1 disagree: U-01 is listed "beside W0", but it needs R-01. AU-01 and A-05 are listed after A-02, but the table says A-01. A-01's "cleared canvas" needs a device, which is R-01. | Make §8.4 follow the table; A-01 accepts on "loading bar, then the shell is alive". |

## 11. Models per package (RUST-PLAN §8.3)

Mostly right. Two changes:

- G-02 (world, places, placeLots: bit-exact generator base under the pins) should go to Opus, not Sonnet.
- W0-001 should go to Sonnet (§8).

U-03..U-07 as Sonnet on top of a Fable-designed kit is fine.

## 12. Small

- §1.5 builds into `web/public/rs/`, a source directory: add it to `.gitignore`, or Vite's `public` copy will sweep stale builds into `dist`.
- W0-015 range 755-1075 contains `load` (fetch, `location`). The note says "no load"; it should also give the range of `load` to skip (≈ :900-915).
- W0-003 `MeshArrays` as `Vec<f32>`/`Vec<u32>` is fine for wave 0. Mark it `// replaced by transferred buffers in A-03` so W0-M does not optimise it.
