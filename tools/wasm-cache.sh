#!/usr/bin/env bash
# The Rust client's six wasm packages (web/.rs/pkg/<pkg>: client, shell, sw, audio, ml, simworker), built once per
# content and kept: `cargo client-loader` and `cargo site` call it.
#
#   tools/wasm-cache.sh <pkg>     the package made ready in this checkout
#   tools/wasm-cache.sh key <pkg> the key it is kept under
#
# The packages build in LL_RS_PROFILE (release, the default, optimised by the native wasm-opt on PATH: `brew install
# binaryen`, CI's tools/ci-binaryen.sh; or client-dev, as built), the client with LL_RS_FEATURES (`bench`, `dev`), the simworker with its `bench`.
# The audio engine has no wasm-bindgen: its package is the bare module. The service worker's (sw) has wasm-bindgen's
# classic no-modules glue: `cargo site` inlines both in the classic script `isolation-sw.js` (A-08).
#
# The key is a hash of everything the package is built from: the git trees of its crates and of the workspace's
# Cargo.toml, Cargo.lock, .cargo/ and rust-toolchain.toml, the uncommitted changes to them and the untracked files
# among them, the versions of rustc and wasm-bindgen, and this script. A package already made with that key (by this checkout or
# by any other worktree of the repo) is copied from ~/.cache/idyll-lives/wasm-pkg/<pkg>/<key>/; otherwise it is
# built here (cargo in this checkout's target/, then wasm-bindgen), kept there and copied. A build holds the key's
# lock, so two worktrees asking for the same package at once build it once. LL_WASM_CACHE=0 builds without the
# cache, and so does CI ($CI set) unless LL_WASM_CACHE=1 says otherwise. LL_WASM_CACHE_DIR keeps the packages elsewhere.
set -euo pipefail
cd "$(dirname "$0")/.."

mode=build
if [ "${1:-}" = key ]; then mode=key; shift; fi
pkg=${1:?usage: tools/wasm-cache.sh [key] client|shell|sw|audio|ml|simworker}
profile=${LL_RS_PROFILE:-release} features='' bindgen=1
# (Everything the client and the model runtime are built from: the client crates and their path dependencies.)
client_inputs="crates/client crates/sound crates/voice crates/sim-core/src crates/sim-core/Cargo.toml"
case "$pkg" in
  client) crate=client inputs=$client_inputs features=${LL_RS_FEATURES:-} ;;
  shell) crate=client-shell inputs="crates/client/shell crates/client/web crates/client/base" ;;
  sw) crate=client-sw inputs="crates/client/sw" ;;
  audio) crate=audio-engine bindgen=0 inputs="crates/client/audio-engine crates/sound" ;;
  ml) crate=client-ml inputs=$client_inputs ;;
  simworker) crate=sim-worker inputs="crates/sim-worker crates/sim-core/src crates/sim-core/Cargo.toml crates/client/base crates/client/web"
    # (A bench client's simulation times its wire too.)
    if [[ ${LL_RS_FEATURES:-} == *bench* ]]; then features=bench; fi ;;
  *) echo "tools/wasm-cache.sh: no package $pkg (client, shell, sw, audio, ml or simworker)" >&2; exit 2 ;;
esac
out=web/.rs/pkg/$pkg
case "$profile" in release | client-dev) ;; *) echo "tools/wasm-cache.sh: LL_RS_PROFILE is release or client-dev, not $profile" >&2; exit 2 ;; esac
# (What every package is built with besides its crates: the profiles, the locked versions, the simd128 flag, the toolchain.)
inputs="$inputs Cargo.toml Cargo.lock .cargo rust-toolchain.toml"
lib=${crate//-/_}

# The native wasm-opt on PATH (`brew install binaryen`; CI: tools/ci-binaryen.sh), for a release build.
wasm_opt=
if [ "$profile" = release ]; then
  wasm_opt=$(command -v wasm-opt || true)
  [ -n "$wasm_opt" ] || [ "$mode" = key ] || { echo "tools/wasm-cache.sh: no wasm-opt on PATH for a release build (brew install binaryen, or tools/ci-binaryen.sh)" >&2; exit 1; }
fi

# The release optimisations: -O3, no names or producers; never -tnh/-iit (traps-never-happen, ignore-implicit-traps):
# with `panic = "abort"` every panic is a trap. The features are rustc's, passed explicitly. On file $1 in place.
optimise() {
  "$wasm_opt" --enable-simd --enable-bulk-memory --enable-bulk-memory-opt --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue --enable-call-indirect-overlong \
    -O3 --strip-debug --strip-producers "$1" -o "$1"
}

build() {
  # shellcheck disable=SC2086
  cargo build -p "$crate" --target wasm32-unknown-unknown --profile "$profile" --locked ${features:+--features "$features"}
  local wasm=${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/$profile/$lib.wasm
  mkdir -p "$1"
  if [ "$bindgen" = 1 ]; then
    # (The service worker's script is classic, so its glue is too.)
    wasm-bindgen "$wasm" --target "$([ "$pkg" = sw ] && echo no-modules || echo web)" --out-dir "$1"
    wasm=$1/${lib}_bg.wasm
  else
    cp "$wasm" "$1/"
    wasm=$1/$lib.wasm
  fi
  if [ "$profile" = release ]; then optimise "$wasm"; fi
}

if [ "${LL_WASM_CACHE:-$([ -n "${CI:-}" ] && echo 0 || echo 1)}" = 0 ] && [ "$mode" = build ]; then
  build "$out"
  exit 0
fi

sha256() { if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1; }

# shellcheck disable=SC2086
key=$(
  {
    for p in $inputs; do echo "$p $(git rev-parse "HEAD:$p" 2>/dev/null || echo none)"; done
    git diff HEAD --binary -- $inputs
    git ls-files --others --exclude-standard -- $inputs | while read -r f; do echo "$f $(git hash-object "$f")"; done
    rustc -V
    wasm-bindgen -V
    echo "profile=$profile features=$features"
    if [ -n "$wasm_opt" ]; then "$wasm_opt" --version; fi
    # (The build environment and the user's cargo config change the wasm too; grep and cat may find nothing.)
    { env | grep -E '^(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_TARGET_.*RUSTFLAGS|CARGO_PROFILE_|CARGO_BUILD_)' | sort; } || true
    cat ~/.cargo/config.toml 2>/dev/null || true
    # (This script too: its build commands.)
    cat tools/wasm-cache.sh
  } | sha256 | cut -c1-24
)
if [ "$mode" = key ]; then
  echo "$key"
  exit 0
fi

store=${LL_WASM_CACHE_DIR:-$HOME/.cache/idyll-lives/wasm-pkg}/$pkg
kept=$store/$key
mkdir -p "$store"

# The key's lock: a directory (mkdir is atomic), with the holder's pid; one whose holder is gone is taken over.
lock=$kept.lock
until mkdir "$lock" 2>/dev/null; do
  holder=$(cat "$lock/pid" 2>/dev/null || true)
  if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then
    rm -rf "$lock"
    continue
  fi
  echo "wasm-cache: $pkg $key is being built elsewhere; waiting" >&2
  sleep 2
done
echo $$ >"$lock/pid"
trap 'rm -rf "$lock"' EXIT

if [ -d "$kept" ]; then
  echo "wasm-cache: $pkg $key kept, copied" >&2
  touch "$kept"
else
  echo "wasm-cache: $pkg $key not kept, building" >&2
  rm -rf "$kept.new"
  build "$kept.new"
  mv "$kept.new" "$kept"
fi
# (A copy, not a link: Vite refuses files outside the checkout.)
rm -rf "$out"
mkdir -p "$out"
cp "$kept"/* "$out"/
# The newest 12 kept of each package (about 5 MB each for the simulation's), the rest let go.
find "$store" -mindepth 1 -maxdepth 1 -type d ! -name '*.lock' ! -name '*.new' -print0 | xargs -0 ls -dt | tail -n +13 | while read -r old; do rm -rf "$old"; done
