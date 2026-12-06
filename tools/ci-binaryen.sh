#!/usr/bin/env bash
# The native wasm-opt the Rust client's wasm is optimised with (tools/wasm-cache.sh uses the one on PATH, with the
# flags of crates/tools/src/wasmopt.rs: -O3, no names or producers, never -tnh/-iit), put on PATH for the later steps of a
# CI job. binaryen's release, pinned by version and SHA-256, kept under ~/.cache/idyll-lives between runs. Linux x86_64
# only (the runners); on a Mac `brew install binaryen`.
set -euo pipefail

version=133
sha256=2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489
dir=${XDG_CACHE_HOME:-$HOME/.cache}/idyll-lives/binaryen-$version
if [[ ! -x "$dir/bin/wasm-opt" ]]; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  curl --proto '=https' --tlsv1.2 -fsSL -o "$tmp/b.tgz" "https://github.com/WebAssembly/binaryen/releases/download/version_$version/binaryen-version_$version-x86_64-linux.tar.gz"
  echo "$sha256  $tmp/b.tgz" | sha256sum -c -
  mkdir -p "$tmp/x"
  tar -xzf "$tmp/b.tgz" -C "$tmp/x" --strip-components=1
  rm -rf "$dir"
  mkdir -p "$(dirname "$dir")"
  mv "$tmp/x" "$dir"
fi
if [[ -n "${GITHUB_PATH:-}" ]]; then echo "$dir/bin" >> "$GITHUB_PATH"; fi
"$dir/bin/wasm-opt" --version
