#!/usr/bin/env bash
# A new worktree in idyll-lives-worktrees/ beside the main checkout, its target/ and web/node_modules seeded from another checkout as
# APFS clones (`cp -c`: no disk used until a file changes), so its first build reuses that checkout's dependencies and
# `bun install` is not needed.
#
#   tools/worktree-new.sh <branch> [<base>]  branch <branch> from <base> (default HEAD), in a folder named like it
#                                            (p5/bundle: p5-bundle); seeded from this checkout
#   LL_SEED_FROM=<dir> tools/worktree-new.sh ...   seeded from <dir> (pick one on the same base, built in the profiles you need)
#
# Measured 2026-12-01 (loaded M3, jobs = 4): `cargo test -p sim-core --no-run` 222 s from empty, 176 s seeded; the
# workspace's own crates still build (their paths differ), the dependencies don't. Remove with `git worktree remove --force`.
set -euo pipefail
branch=${1:?usage: tools/worktree-new.sh <branch> [<base>]}
base=${2:-HEAD}
cd "$(dirname "$0")/.."
from=${LL_SEED_FROM:-$PWD}
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
dir=$(dirname "$main")/idyll-lives-worktrees/${branch//\//-}
[ -e "$dir" ] && { echo "worktree-new: $dir exists" >&2; exit 1; }

git worktree add -b "$branch" "$dir" "$base"
for p in target web/node_modules; do
  if [ -d "$from/$p" ]; then
    mkdir -p "$(dirname "$dir/$p")"
    s=$(date +%s)
    cp -c -R "$from/$p" "$dir/$p" 2>/dev/null || cp -R "$from/$p" "$dir/$p"
    echo "worktree-new: $p seeded from $from ($(( $(date +%s) - s )) s)"
  fi
done
echo "$dir"
