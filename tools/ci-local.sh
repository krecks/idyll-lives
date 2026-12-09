#!/usr/bin/env bash
# The CI jobs' steps, in one place: .github/workflows/ci.yml's jobs run each as
# `tools/ci-local.sh <step>`, and run here with no step they all go, before a push or a pull request,
# so what goes up arrives green.
#
# The Bun steps run on the Bun CI pins (ci.yml's `bun-version`), fetched with bunx where the one
# installed differs: another Bun can pass what CI's fails.
#
#   tools/ci-local.sh            every step, the slow tests too (about 20 minutes)
#   tools/ci-local.sh --quick    pins fmt clippy sim clients clips
#   tools/ci-local.sh clips sim  those steps
#   SEED_BASE=3 tools/ci-local.sh generated
#                                the generated-world checks over other sample worlds (default 0:
#                                CI's). The same seed base makes the same worlds, so a failure
#                                replays.
#   SEED_BASES="0 1 2 3 4 5" tools/ci-local.sh generated
#                                the release gate: every base's worlds made at once, the houses
#                                checked once, then each base's worlds run in turn (the first to
#                                fail ends it). FAIL_FAST=1 also stops a base's other worlds once
#                                one has failed.
#   SLOW_TESTS=1 tools/ci-local.sh sim clients
#                                with the slow tests (`slow-tests` features): the simulation's long
#                                runs, and client-game's and client-worldgen's whole-world goldens. A
#                                pull request's CI leaves them out; a tag's and a run by hand have
#                                them, as does this script run with no step.
#
# Steps: pins fmt clippy sim clients generated clips tools sizes uses models built art wasm.
set -euo pipefail
cd "$(dirname "$0")/.."

all=(pins fmt clippy sim clients generated clips tools sizes uses models built art wasm)
quick=(pins fmt clippy sim clients clips)

pinned=$(sed -nE 's/^ *bun-version: *([0-9.]+).*/\1/p' .github/workflows/ci.yml | head -1)
[[ -n "$pinned" ]] || { echo "No bun-version in .github/workflows/ci.yml" >&2; exit 1; }
bun_ci=(bun)
# (CI runs the Rust steps before it sets Bun up.)
if command -v bun >/dev/null && [[ "$(bun --version)" != "$pinned" ]]; then
  echo "Bun $(bun --version) here, $pinned in CI: the Bun steps run on $pinned (bunx)."
  bun_ci=(bunx "bun@$pinned")
fi

# cargo-nextest when installed (CI installs it): every test in its own process, the binaries at once, about twice
# `cargo test`'s speed (the client crates' 38 s against 75 s, 2026-12-01). It runs no doctests: these crates have
# none (their doc blocks are `text`). Its own `--profile` is its config's, so Cargo's is `--cargo-profile`.
if command -v cargo-nextest >/dev/null; then
  run_tests=(cargo nextest run) cargo_profile=--cargo-profile
else
  run_tests=(cargo test) cargo_profile=--profile
fi

step() {
  printf '\n== %s\n' "$1"
  case "$1" in
    # Accepted parts held by their sha256 (tools/pins/pins.json).
    pins) cargo pins ;;
    fmt) cargo fmt --all --check ;;
    # The slow tests too (behind their features, so a plain build never compiles them).
    clippy) cargo clippy --workspace --all-targets --features sim-core/slow-tests,client-game/slow-tests,client-worldgen/slow-tests --locked -- -D warnings ;;
    # (The long runs only with SLOW_TESTS: `#[cfg_attr(not(feature = "slow-tests"), ignore)]`.) Then
    # tickbench, which `cargo test` only compiles, run once (the tests' build, so its timings are rough).
    sim)
      "${run_tests[@]}" -p sim-core -p content-pack -p sim-types --locked ${SLOW_TESTS:+--features slow-tests}
      cargo run -p sim-core --example tickbench --locked ${SLOW_TESTS:+--features slow-tests}
      ;;
    # The Rust client's crates (crates/client/*, the sim worker): their unit and golden tests (the goldens the
    # TypeScript client recorded, kept as fixtures in the crates), which read the content in web/public.
    clients) "${run_tests[@]}" --locked -p client -p audio-engine -p client-audio -p client-base -p client-game -p client-logic -p client-media -p client-ml -p client-render -p client-scene -p client-shell -p client-sw -p client-ui -p client-web -p client-worldgen -p sim-worker ${SLOW_TESTS:+--features client-game/slow-tests,client-worldgen/slow-tests} ;;
    # The ignored generated_* tests need sample files made first. In Cargo.toml's `checks` profile
    # (optimised, the debug assertions and overflow checks kept, the ticks the same to the bit): the
    # 43-game-hour runs are some 95 % ticking, so its build pays for itself many times over.
    generated)
      local out base pids=()
      out=$(mktemp -d)
      # (Gone even when a test fails, which ends the script, as are samples still being made; the
      # path taken now, as `out` is this step's own. `|| true`: no samples left is no failure.)
      trap "kill \$(jobs -p) 2>/dev/null || true; rm -rf '$out'" EXIT
      # Worlds three per kind (every one Big), the same seed base making the same worlds: every base's
      # made at once (one process each), then the houses once.
      # (`--no-timing`: their time budgets were measured on an M3 Pro, so a slower or busy machine
      # doesn't fail the gate; the timings are still printed.)
      cargo build -q -p ll-tools --profile tools --bin world-sample --bin house-sample --locked
      local bases=${SEED_BASES:-${SEED_BASE:-0}}
      for base in $bases; do
        echo "Sample worlds of seed base $base."
        cargo world-sample "$out/worlds-$base.json" 3 --seed-base "$base" --no-timing > "$out/sample-$base.log" 2>&1 &
        pids+=($!)
      done
      cargo house-sample "$out/houses.json" --no-timing
      # (shortcut: waited for in turn, so a later base's failure waits on the earlier ones' samples;
      # `wait -n` once macOS's bash is past 3.2.)
      local k=0
      for base in $bases; do
        wait "${pids[$k]}" || { cat "$out/sample-$base.log"; echo "The sample worlds of seed base $base failed." >&2; exit 1; }
        cat "$out/sample-$base.log"
        k=$((k + 1))
      done
      local test=(cargo test -p sim-core --locked --profile checks --test sim -- --ignored)
      # First what only loads the worlds (and the houses, the first time): a fault there stops the
      # step before the long run. Then the long run, its per-world times shown (`--nocapture`).
      local houses=generated_houses::
      for base in $bases; do
        # (`$houses` unquoted: gone once the houses are checked.)
        if ! HOUSES="$out/houses.json" WORLDS="$out/worlds-$base.json" "${test[@]}" $houses generated_worlds::generated_worlds_are_driven_across ||
          ! WORLDS="$out/worlds-$base.json" "${test[@]}" generated_worlds::generated_worlds_cars_keep_to_the_roads --nocapture; then
          echo "The generated-world checks failed on seed base $base (again: SEED_BASE=$base tools/ci-local.sh generated)." >&2
          exit 1
        fi
        houses=
      done
      rm -rf "$out"
      ;;
    # The residents' clips on both bodies at every life stage (known failures: tools/characters/clip-baseline.json).
    clips) cargo check-clips --body all --stage all ;;
    # The character build, the object gate, the models' kernel, runner and families, and the content and
    # texture tools, in the build the aliases above and below run (Cargo.toml's `tools` profile).
    tools) "${run_tests[@]}" -p ll-tools -p ll-dev -p ll-bench -p sound -p artkit -p ll-art -p art-nature -p art-wet -p art-rooms -p art-packs -p art-outside -p art-things "$cargo_profile" tools --locked ;;
    # Every shipped model against the reference's kinds (what is outside held by tools/art/gate-baseline.json);
    # every use the renderer can play; every model at the gate, with the Khronos glTF validator (web/'s package,
    # about 10 s).
    sizes) cargo review sizes --check ;;
    uses) cargo review uses --check ;;
    models) (cd web && "${bun_ci[@]}" install --frozen-lockfile) && cargo check-glb --validate ;;
    # What the game builds as it runs (houses near and far, the lots' buildings closed, a street, fences, cars) at the models'
    # gate: a fixed set of samples dumped by the game's own generators (about 2 s; no browser, no wasm, no
    # packages), then held to the same rules, what they find today by tools/art/gate-baseline.json (about 12 s).
    built) cargo built-dump target/built && cargo check-glb --built target/built ;;
    # Every family of item models built again in memory and held to the committed files, packs and centres, byte
    # for byte (crates/art; about 10 s on twelve cores on top of the tools' build): a model changed in code and not rebuilt, or a
    # build that gives other bytes on another machine, fails here.
    art) cargo art --all --check ;;
    # The Rust client's six wasm modules as the release builds them (tools/wasm-cache.sh: release profile, fat LTO,
    # native wasm-opt when on PATH: tools/ci-binaryen.sh) held to their size budgets (tools/ci-wasm-size.sh).
    wasm)
      local pids=() p fail=0
      tools/wasm-cache.sh client &
      pids+=($!)
      sleep 0.25
      for p in simworker shell ml audio sw; do
        tools/wasm-cache.sh "$p" &
        pids+=($!)
      done
      for p in "${pids[@]}"; do wait "$p" || fail=1; done
      ((fail == 0))
      tools/ci-wasm-size.sh
      ;;
    *)
      echo "unknown step: $1 (steps: ${all[*]})" >&2
      return 2
      ;;
  esac
}

if [[ $# -eq 0 ]]; then
  set -- "${all[@]}"
  export SLOW_TESTS=${SLOW_TESTS-1}
elif [[ "$1" == "--quick" ]]; then
  set -- "${quick[@]}"
fi
for s in "$@"; do step "$s"; done
[[ $# -gt 1 ]] && printf '\n== All green (%s)\n' "$*"
exit 0
