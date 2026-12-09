#!/bin/sh
# Keep Spotlight out of the generated folders (macOS): an empty .metadata_never_index file tells mds to skip
# that folder and everything under it, so builds of tens of GB are not indexed as they are written. Run it after
# a fresh clone; worktrees made by tools/worktree-new.sh get target/'s marker with the clone.
cd "$(dirname "$0")/.." || exit 1
for d in .git .cargo target web/node_modules web/.rs web/.site web/.assets web/public/voice web/public/llm \
	web/public/bench debug-reports debug-states bench-results dev-logs tools/art/previews; do
	[ -d "$d" ] || continue
	: >"$d/.metadata_never_index" && echo "excluded $d"
done
