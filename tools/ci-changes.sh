#!/usr/bin/env bash
# Which of CI's gated jobs (.github/workflows/ci.yml: rust, tools, client) a file can affect, and so which of them a
# change has to run, and the hash of the files each job reads (its passed result is remembered under it). One map
# for both, in `jobs_for` below: a path it doesn't know runs every job.
#
#   tools/ci-changes.sh changed <base> [<head>]   the jobs a change from <base> to <head> (default
#                                                 HEAD) runs, as `rust=true` lines (ci.yml's
#                                                 `changes` job writes them to its outputs); the
#                                                 files and their jobs on stderr
#   tools/ci-changes.sh all                       every job (a push to main, a tag, a run by hand)
#   tools/ci-changes.sh key <job> [<commit>]      the hash of the files <job> reads at <commit>
#                                                 (default HEAD), with SLOW_TESTS
#   tools/ci-changes.sh jobs <path>...            each path's jobs (to check the map)
#
# The map comes from what each step of tools/ci-local.sh opens:
#   rust   fmt and clippy over the whole workspace: crates/, Cargo.toml and .lock, .cargo/, the
#          toolchain; clippy builds sim-core's tests and examples, which `include_str!`
#          web/public/content files; the sim tests read web/public/content and web/public/assets
#          (the manifests, and every model they name must be there); the Rust client's crates' tests
#          (crates/client, crates/sim-worker: their goldens are in the crates) read web/public.
#   tools  ll-tools (on sim-core and the client crates it runs: base, worldgen, scene, media, game, logic) and its
#          tests: crates/, Cargo.*, .cargo/, the toolchain; web/: web/public (assets, content, the voice and LLM
#          licences), web/rs (the site's pages), web/package.json and bun.lock (the glTF validator of
#          `check-glb --validate`); the clip check (tools/characters/clip-baseline.json, the rig in
#          web/public/assets/characters); tools/pins/pins.json (pinned files in crates/), tools/art/centres.json and
#          tools/art/gate-baseline.json (check-glb), tools/art/validate.ts (`check-glb --validate`), every family of
#          models rebuilt and held to the committed files (`art`: crates/art, crates/artkit, web/public/assets' models
#          and packs, tools/art/centres.json), docs/review/reference.json (`review sizes` and `uses`).
#   client the Rust client's wasm modules (tools/wasm-cache.sh's six: client, shell, sw, audio, ml, simworker) built as
#          the release builds them and held to the size budgets (tools/ci-wasm-size.sh, tools/wasm-size-baseline.txt):
#          crates/client, crates/sim-worker, crates/sim-core/src, crates/sound, crates/voice, patches/ (the carried
#          wgpu), Cargo.*, .cargo/, the toolchain. tools/wasm-cache.sh, which every wasm build goes through, runs every
#          job (the default).
# ci.yml itself (the jobs, bun-version, SLOW_TESTS), tools/ci-local.sh, tools/ci-runner.sh (the
# runner's Rust) and this script run every job. Read by no step (checked by grep), so no job:
# README.md, CHANGELOG.md (pages.yml's version check reads it, on a tag), PLAN.md, LICENSE, docs/ but review/reference.json, .gitignore,
# .git-blame-ignore-revs, pages.yml, crates/tools/README.md, the models' guides and notes (crates/art's
# .md files), tools/characters/README.md, tools/art/README.md, and the tools no job runs: tools/bench,
# tools/render (the pipeline probe).
set -euo pipefail
cd "$(dirname "$0")/.."

JOBS="rust tools client"

# The gated jobs a path can affect, space-separated ("" for none), into J (no subshell: `key` asks
# for every tracked file).
jobs_for() {
  case "$1" in
    .github/workflows/ci.yml | tools/ci-local.sh | tools/ci-changes.sh | tools/ci-runner.sh) J="rust tools client" ;;
    rust-toolchain.toml | Cargo.toml | Cargo.lock | .cargo/*) J="rust tools client" ;;
    crates/tools/README.md | crates/art/*.md | crates/client/*.md | crates/client/*/*.md) J="" ;;
    crates/sim-core/src/* | crates/content-pack/* | crates/sound/*) J="rust tools client" ;;
    # The Rust client's crates (ll-tools runs some of them) and the ones its wasm modules are built from.
    crates/client/*) J="rust tools client" ;;
    crates/sim-worker/* | crates/voice/* | patches/*) J="rust client" ;;
    crates/*) J="rust tools" ;;
    web/public/content/* | web/public/assets/*) J="rust tools" ;;
    web/*) J="tools" ;;
    tools/characters/README.md | tools/art/README.md) J="" ;;
    tools/characters/* | tools/pins/* | tools/art/* | docs/review/reference.json) J="tools" ;;
    tools/ci-wasm-size.sh | tools/ci-binaryen.sh | tools/wasm-size-baseline.txt) J="client" ;;
    README.md | CHANGELOG.md | PLAN.md | LICENSE | docs/* | .gitignore | .git-blame-ignore-revs | \
      .github/workflows/pages.yml | tools/bench/* | tools/render/*)
      J="" ;;
    # Anything else: every job, until the map says otherwise.
    *) J="rust tools client" ;;
  esac
}

has() { case " $1 " in *" $2 "*) return 0 ;; esac; return 1; }

sha256() { if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1; }

case "${1:-}" in
  jobs)
    shift
    for p in "$@"; do
      jobs_for "$p"
      printf '%s: %s\n' "$p" "${J:-none}"
    done
    ;;
  all)
    for j in $JOBS; do echo "$j=true"; done
    ;;
  changed)
    base=${2:?changed <base> [<head>]}
    head=${3:-HEAD}
    run=""
    n=0
    # (Without rename detection: a rename is its old path deleted and its new one added, both counted.)
    while IFS= read -r -d '' p; do
      n=$((n + 1))
      jobs_for "$p"
      echo "  $p: ${J:-none}" >&2
      for j in $J; do has "$run" "$j" || run="$run $j"; done
    done < <(git diff --name-only --no-renames -z "$base" "$head" --)
    echo "$n changed files; jobs to run:${run:- none}" >&2
    for j in $JOBS; do if has "$run" "$j"; then echo "$j=true"; else echo "$j=false"; fi; done
    ;;
  key)
    job=${2:?key <job> [<commit>]}
    has "$JOBS" "$job" || { echo "no job $job (jobs: $JOBS)" >&2; exit 2; }
    commit=${3:-HEAD}
    # Every tracked file the job reads, by its blob hash and mode (a new or gone file changes it
    # too), then the slow tests' switch: the same hash, the same inputs.
    {
      while IFS= read -r -d '' entry; do
        p=${entry#*$'\t'}
        jobs_for "$p"
        if has "$J" "$job"; then printf '%s\0' "$entry"; fi
      done < <(git ls-tree -r -z --full-tree "$commit")
      printf 'job=%s\0SLOW_TESTS=%s\0' "$job" "${SLOW_TESTS:-}"
    } | sha256
    ;;
  *)
    echo "usage: tools/ci-changes.sh changed <base> [<head>] | all | key <job> [<commit>] | jobs <path>..." >&2
    exit 2
    ;;
esac
