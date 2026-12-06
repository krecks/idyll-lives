#!/usr/bin/env bash
# The Rust client's wasm modules held to their size budgets (RUST-PLAN.md 1.6), measured as the site ships them: the
# release build optimised by wasm-opt (`cargo client-loader`, `bun run rs` or `tools/ci-local.sh wasm` made them in
# web/.rs/pkg/<package>/), gzip -9 and raw bytes.
#
#   tools/ci-wasm-size.sh            check: over a budget, or more than 2 % over the baseline's gzip size, fails
#   tools/ci-wasm-size.sh --update   write tools/wasm-size-baseline.txt from this build, and print `twiggy top` of every
#                                    module that grew (put it in the pull request that grows one)
#   WASM_PKG=<dir>                   where the packages are (default web/.rs/pkg)
#
# A module's baseline moves only in the commit that grows it: the diff of tools/wasm-size-baseline.txt is the review.
set -euo pipefail
cd "$(dirname "$0")/.."

dir=${WASM_PKG:-web/.rs/pkg}
baseline=tools/wasm-size-baseline.txt
# package file gzip-budget raw-budget (bytes). client: owner 2026-11-30; shell: 120 KB (owner 2026-12-01, raised from 90 KB at 84 KB after D-02C);
# sw: the service worker, inlined in its script (a few KB of logic over wasm-bindgen's); audio and ml: plan 1.6; simworker: the TypeScript client's sim wasm today (4.43 MB raw, 1.17 MB brotli; here gzip, 1.7 MB, just over the 1.63 measured at T-05). Raised to 6 MB raw / 2.3 MB gzip (owner, 2026-12-01: was at 99 % raw).
budgets='
client      client_bg.wasm        10000000 30000000
shell       client_shell_bg.wasm  120000     480000
sw          client_sw_bg.wasm     25000      100000
audio       audio_engine.wasm     150000     600000
ml          client_ml_bg.wasm     700000     3000000
simworker   sim_worker_bg.wasm    2300000    6000000
'

gz() { gzip -9 -c "$1" | wc -c | tr -d ' '; }
raw() { wc -c < "$1" | tr -d ' '; }

now=$(mktemp)
trap 'rm -f "$now"' EXIT
fail=0
while read -r pkg file gzmax rawmax; do
  [[ -n "$pkg" ]] || continue
  f=$dir/$pkg/$file
  if [[ ! -f "$f" ]]; then echo "ci-wasm-size: $f missing (cargo client-loader builds it)" >&2; exit 1; fi
  g=$(gz "$f") r=$(raw "$f")
  echo "$pkg $g $r" >> "$now"
  printf '%-10s gzip %9d / %9d  raw %9d / %9d\n' "$pkg" "$g" "$gzmax" "$r" "$rawmax"
  if ((g > gzmax)); then echo "ci-wasm-size: $pkg is $g bytes gzip, over its budget of $gzmax" >&2; fail=1; fi
  if ((r > rawmax)); then echo "ci-wasm-size: $pkg is $r bytes raw, over its budget of $rawmax" >&2; fail=1; fi
done <<< "$budgets"

if [[ "${1:-}" == --update ]]; then
  while read -r pkg g r; do
    old=$(awk -v p="$pkg" '$1 == p { print $2 }' "$baseline" 2>/dev/null || true)
    if [[ -n "$old" ]] && ((g * 100 > old * 100)) && command -v twiggy >/dev/null; then
      file=$(awk -v p="$pkg" '$1 == p { print $2 }' <<< "$budgets")
      echo "== $pkg grew from $old to $g bytes gzip: twiggy top"
      twiggy top -n 25 "$dir/$pkg/$file" || true
    fi
  done < "$now"
  { echo "# package gzip-bytes raw-bytes: tools/ci-wasm-size.sh --update (RUST-PLAN.md 1.6: more than 2 % over this fails)"; cat "$now"; } > "$baseline"
  exit "$fail"
fi

while read -r pkg g r; do
  old=$(awk -v p="$pkg" '$1 == p { print $2 }' "$baseline" 2>/dev/null || true)
  [[ -n "$old" ]] || { echo "ci-wasm-size: $pkg has no baseline in $baseline (--update)" >&2; fail=1; continue; }
  if ((g * 100 > old * 102)); then
    echo "ci-wasm-size: $pkg grew from $old to $g bytes gzip (over 2 %): tools/ci-wasm-size.sh --update, with its twiggy top in the pull request" >&2
    fail=1
  fi
done < "$now"
exit "$fail"
