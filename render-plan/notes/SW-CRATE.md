# SW-CRATE The service worker in its own module

Branch `p5/sw-crate` (worktree `idyll-lives-worktrees/p5-sw-crate`), on `feat/render-rs` at d01b5751c. Owner decision
2026-11-30: a crate may be added for this.

## What was built

- **`crates/client/sw` (`client-sw`)**: A-08's `client-shell/src/sw.rs` moved as it was (`git mv`) to the crate's
  `lib.rs`: `sw_main`, `keep`, `stays` and the 6 tests. Its dependencies are only `js-sys`, `wasm-bindgen`,
  `wasm-bindgen-futures` and the 20 `web-sys` features it uses. The two `format!` calls became `concat` (no
  `core::fmt` for them). Release profile `opt-level = "s"` (as `client-ui` and `client-web`; `"z"` measured 0.6 KB
  gzip larger), wasm-opt -O3 like the other modules.
- **`client-shell`**: `pub mod sw` gone, and the 16 `web-sys` features A-08 added for it (Cache, FetchEvent,
  ServiceWorkerGlobalScope, ...) with it; nothing else used them.
- **`tools/wasm-cache.sh`**: a sixth Rust package `sw` (crate `client-sw`, keyed on `crates/client/sw`), built with
  wasm-bindgen's `--target no-modules` (classic glue) in place of the shell's second wasm-bindgen run and `cmp`.
- **`cargo site` / `cargo client-loader`** (`crates/tools/src/site.rs`): builds the `sw` package with the others and
  writes `isolation-sw.js` from `pkg/sw/client_sw.js` and `client_sw_bg.wasm`; the inlined base64 is now
  `const MODULE` (was `SHELL`). The module is not shipped as its own file: it only lives inside the script.
- **CI and size**: `tools/ci-local.sh` (`wasm` builds six, `clients` tests `-p client-sw`), `tools/ci-wasm-size.sh`
  (budget `sw` 25,000 B gzip / 100,000 B raw; shell keeps 90 KB), `tools/wasm-size-baseline.txt` (shell 82,405 and a
  new sw row, from the release build below; written by hand as `--update` would, the M1 build's pkg was replaced by
  the dev one before the run), comments in
  `ci.yml`, `pages.yml`, `tools/ci-changes.sh` (whose `client` path set already covers `crates/client`).
- **Licences**: `client-sw` in `licenses.rs`' `ROOTS` (no new third-party crate: its dependencies are the shell's).
- Docs: `render-plan/tests.md` row 75, `tools/bench/README.md` `rs-sw.mjs` row and the script's header.

## Measures

Release `cargo site` built on the M1 (wasm-opt, gzip -9); start timed on this Mac (M3 Pro) in Chromium 156: the
script without its last `sw_main` line run in a fresh dedicated worker, glue + base64 decode + sync compile +
instantiate, median of 7 after one warm-up (timer steps 0.1 ms: no isolation on that page).

| | JS `isolation-sw.js` | Before (A-08: shell inlined) | After (`client-sw` inlined) |
|---|---|---|---|
| `client-shell` wasm | - | 227,228 B / 89,583 B gzip | **205,408 B / 82,405 B gzip** (82,373 before A-08) |
| Worker module | - | the shell's, 227,228 B | **47,000 B / 19,408 B gzip** |
| Worker glue (no-modules) | - | the shell's (not measured alone) | 31,124 B / 5,525 B gzip |
| `isolation-sw.js` | 6,688 B / 2,713 B gzip | 393,616 B / 132,869 B gzip | **94,045 B / 32,366 B gzip** (-76 %) |
| Script start | ~0 ms | 1.10 ms | **0.60 ms** |

Checks: `cargo test -p client-sw` 6/6 (the `isolationWorker` cases), `-p client-shell` 5/5, `-p ll-tools site` 8/8,
`licen` 7/7; clippy `-D warnings` clean on `client-sw` and `client-shell` (native and wasm32) and `ll-tools --lib`;
`cargo site` (release, wasm32) built, `THIRD-PARTY-LICENSES.txt` 105 crates (no new third-party one).
`rs-sw.mjs` on that site: Chromium 156 all 8 (hard reload included), WebKit 26.5 (Playwright 1.62) and Firefox 161
(BiDi) steps 1-3 all ok, as A-08 ran them. `rs-fit.mjs` 46/46 on `cargo client-loader --dev --bench` (Chromium,
WebGPU).

## Different from the plan

- RUST-PLAN.md 1.4 puts `sw_main` in `client-shell`; it is now `client-sw` (owner decision 2026-11-30). RUST-PLAN.md
  is not edited by packages: the plan's 1.4 line should be updated at the next plan pass.

## Open points

- The worker module is still 19.4 KB gzip for a few hundred lines: wasm-bindgen-futures, the allocator and the
  glue's closures. Not chased further (the script is 32 KB gzip against 133; a hand-written JS worker would be 2.7 but
  the owner's rule is Rust). `twiggy` names are stripped in the release module; a `--debug` build would show them.
- The re-ask of `isolation-sw.js` on navigations (A-08's open point) still costs the script's size where no ETag/304
  is sent; it is now 32 KB, not 133.
- RUST-PLAN.md 1.4 still says the shell holds `sw_main` (packages do not edit the plan).
