#!/usr/bin/env bash
# The game's three wasm packages (web/src/<pkg>/wasm-pkg: the simulation's, the sounds' and the voice's), and the
# Rust client's five (web/.rs/pkg/<pkg>: client, shell, audio, ml, simworker), built once per content and kept:
# `bun run wasm`, `bun run sound`, `bun run voice:wasm` and `cargo client-loader` (`bun run rs`, `bun run rs:dev`)
# call it.
#
#   tools/wasm-cache.sh <pkg>     the package made ready in this checkout
#   tools/wasm-cache.sh key <pkg> the key it is kept under
#
# The Rust client's packages build in LL_RS_PROFILE (release, the default, optimised by a native wasm-opt when one
# is on PATH, else `cargo wasm-opt`; or client-dev, as built), the client with LL_RS_FEATURES (`bench`, `dev`).
# The audio engine has no wasm-bindgen: its package is the bare module.
#
# The key is a hash of everything the package is built from: the git trees of its crates and of the workspace's
# Cargo.toml, Cargo.lock, .cargo/ and rust-toolchain.toml, the uncommitted changes to them and the untracked files
# among them, the versions of rustc and wasm-bindgen, and this script. A package already made with that key (by this checkout or
# by any other worktree of the repo) is copied from ~/.cache/idyll-lives/wasm-pkg/<pkg>/<key>/; otherwise it is
# built here (cargo in this checkout's target/, then wasm-bindgen), kept there and copied. A build holds the key's
# lock, so two worktrees asking for the same package at once build it once. LL_WASM_CACHE=0 builds without the
# cache, as it always did, and so does CI ($CI set: Pages' `bun run wasm`) unless
# LL_WASM_CACHE=1 says otherwise. LL_WASM_CACHE_DIR keeps the packages elsewhere.
set -euo pipefail
cd "$(dirname "$0")/.."

mode=build
if [ "${1:-}" = key ]; then mode=key; shift; fi
pkg=${1:?usage: tools/wasm-cache.sh [key] sim|sound|voice|client|shell|audio|ml|simworker}
profile=release features='' bindgen=1 rs=0
# (Everything the client and the model runtime are built from: the client crates, their path dependencies, the wgpu patch.)
client_inputs="crates/client crates/sound crates/voice crates/sim-core/src crates/sim-core/Cargo.toml patches"
case "$pkg" in
  sim) crate=sim-wasm out=web/src/core/wasm-pkg inputs="crates/sim-core/src crates/sim-core/Cargo.toml crates/sim-wasm" ;;
  sound) crate=sound-wasm out=web/src/audio/wasm-pkg inputs="crates/sound crates/sound-wasm" ;;
  voice) crate=voice-wasm out=web/src/voice/wasm-pkg inputs="crates/voice crates/voice-wasm" ;;
  client) crate=client rs=1 inputs=$client_inputs features=${LL_RS_FEATURES:-} ;;
  shell) crate=client-shell rs=1 inputs="crates/client/shell crates/client/web" ;;
  audio) crate=audio-engine rs=1 bindgen=0 inputs="crates/client/audio-engine crates/sound" ;;
  ml) crate=client-ml rs=1 inputs=$client_inputs ;;
  simworker) crate=sim-worker rs=1 inputs="crates/sim-worker crates/sim-core/src crates/sim-core/Cargo.toml crates/client/base crates/client/web" ;;
  *) echo "tools/wasm-cache.sh: no package $pkg (sim, sound, voice, client, shell, audio, ml or simworker)" >&2; exit 2 ;;
esac
if [ "$rs" = 1 ]; then
  out=web/.rs/pkg/$pkg
  profile=${LL_RS_PROFILE:-release}
  case "$profile" in release | client-dev) ;; *) echo "tools/wasm-cache.sh: LL_RS_PROFILE is release or client-dev, not $profile" >&2; exit 2 ;; esac
fi
# (What every package is built with besides its crates: the profiles, the locked versions, the simd128 flag, the toolchain.)
inputs="$inputs Cargo.toml Cargo.lock .cargo rust-toolchain.toml"
lib=${crate//-/_}

# The native wasm-opt on PATH (`brew install binaryen`), not binaryen.js's script that `bun run` puts first; none: empty.
native_wasm_opt() {
  type -ap wasm-opt 2>/dev/null | grep -v node_modules | head -n 1 || true
}
wasm_opt=$([ "$rs" = 1 ] && [ "$profile" = release ] && native_wasm_opt || true)

# The release optimisations of `cargo wasm-opt` (crates/tools/src/wasmopt.rs: -O3, no names or producers; never
# -tnh/-iit, every panic is a trap), on file $1 in place.
optimise() {
  if [ -z "$wasm_opt" ]; then
    cargo wasm-opt "$1"
    return
  fi
  "$wasm_opt" --enable-simd --enable-bulk-memory --enable-bulk-memory-opt --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue --enable-call-indirect-overlong \
    -O3 --strip-debug --strip-producers "$1" -o "$1"
}

build() {
  # shellcheck disable=SC2086
  cargo build -p "$crate" --target wasm32-unknown-unknown --profile "$profile" --locked ${features:+--features "$features"}
  local wasm=target/wasm32-unknown-unknown/$profile/$lib.wasm
  mkdir -p "$1"
  if [ "$bindgen" = 1 ]; then
    wasm-bindgen "$wasm" --target web --out-dir "$1"
    # (The service worker's script is classic: the shell's module again with wasm-bindgen's no-modules glue, A-08;
    # the module it makes is the same as the web target's, so only the glue is kept, as <lib>_sw.js.)
    if [ "$pkg" = shell ]; then
      wasm-bindgen "$wasm" --target no-modules --no-typescript --out-dir "$1/sw"
      cmp -s "$1/sw/${lib}_bg.wasm" "$1/${lib}_bg.wasm"
      mv "$1/sw/$lib.js" "$1/${lib}_sw.js"
      rm -rf "$1/sw"
    fi
    wasm=$1/${lib}_bg.wasm
  else
    cp "$wasm" "$1/"
    wasm=$1/$lib.wasm
  fi
  if [ "$rs" = 1 ] && [ "$profile" = release ]; then optimise "$wasm"; fi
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
    if [ "$rs" = 1 ] && [ "$profile" = release ]; then if [ -n "$wasm_opt" ]; then "$wasm_opt" --version; else echo binaryen.js; fi; fi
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
