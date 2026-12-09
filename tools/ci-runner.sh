#!/usr/bin/env bash
# Readies a GitHub runner for a CI job, run by .github/workflows/ci.yml's jobs right after the checkout
# (not pages.yml's build: see there): the space the runner's unused toolkits take freed, Rust on the PATH
# for this and the later steps, rustup installed if the machine has none, and the toolchain
# rust-toolchain.toml pins. The Rust build itself comes from the Actions cache (ci.yml's rust-cache steps).
# Another machine needs git, curl, unzip, a C and C++ compiler and libclang (basisu's bindings):
# `apt install build-essential clang libclang-dev curl unzip git`.
set -euo pipefail
cd "$(dirname "$0")/.."

# GitHub's runners start with about 14 GB free; the workspace's debug build takes more. Their unused
# toolkits (Android, .NET, Haskell, CodeQL) make room in a few seconds.
if [[ "${RUNNER_ENVIRONMENT:-}" == github-hosted ]]; then
  sudo rm -rf /usr/local/lib/android /usr/share/dotnet /opt/ghc /usr/local/.ghcup /opt/hostedtoolcache/CodeQL
  df -h / | tail -1
fi

bin="${CARGO_HOME:-$HOME/.cargo}/bin"
export PATH="$bin:$PATH"
if [[ -n "${GITHUB_PATH:-}" ]]; then echo "$bin" >> "$GITHUB_PATH"; fi
if ! command -v rustup >/dev/null; then
  echo "No rustup here: installing it (the toolchain comes next)."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
    sh -s -- -y --no-modify-path --default-toolchain none --profile minimal
fi
rustup toolchain install
rustc --version
cargo clippy --version
