# P2-GPU The open P2 points: GPU time, the kerb line, the overview

> **Stopped by the owner, 2026-12-01 00:20, before the end** (the agent ran on Fable; the owner wants Opus). Where it stood: its final build was being pictured and timed against the base (a long run started 00:01); the depth vertex change was dropped (nothing won), the pane fix kept. The @@RESULT@@ line and the final timing table are not filled in. Nothing here is verified as final: the code builds as last checked by the agent, but the last tests and timings did not finish. A follow-up agent (Opus) should re-run the tests, clippy, the wasm build, the picture pairs and one High timing round, fill in the placeholders, then merge.

Branch `p2fix/gpu-budget` (worktree `idyll-lives-worktrees/p2fix-gpu-budget`), on `feat/render-rs` d01b5751c. Not a
plan row: the P2 points `render-plan/p2-parity.md` left open after FIX-P2-A to D (the Medium frame against
`gpu-budget.md`, the overview's picture, the dark line along road edges in the town view, gates and parked rides).
Built and measured on this Mac (M3 Pro, Chromium 1248, 1920 × 1080). Result files (git-ignored) in
`bench-results/p2gpu/`: `builds/` (a build's `web/.rs` each: `base` the branch point, `f1` this package, `x` the
experiment build), `t/` (the timing runs), `shots/f1`, `shots/f1-lh` (the pictures), `ab.py` (the runner, below).

@@RESULT@@

## What was built

1. **Contact shadows in PlayCanvas's own haze** (`wgsl/overlay.wgsl`): the dark line along road edges in the town
   view. The TS's `contactShadow` material has `GAME_LOOK` off, so `shaders/fog.ts` leaves its `fogPS` alone: the
   depth along the view, counted from the eye, the factor as it is, no veil. The Rust shader used the game's haze,
   which in the town view begins far out (`frame.haze.x`), so a kerb's shadow stayed black where the TS's is the
   haze's blue. P2-PARITY looked at this and wrote it off ("not the contact shadows' fog"): it was.
2. **The menus' town: every tree whole, the sun's map round the view** (`plants.rs` `Plants::whole`,
   `world/watch.rs` `ShadowFollow::overview`, wired in `lot_view.rs`). The TS frames its impostors in the game's town
   view alone (`nature.ts` `frameImpostors`: `town > 0`); the overview draws the plants whole. And in the overview
   PlayCanvas fits the sun's map round the camera's view itself (`sunShadows.ts` `setOverview`, one cascade, shadow
   distance 400 m): the sphere round the view from the near plane to 400 m. `overview` gives that square (in 8 m
   steps, so a drifting camera draws the map again a step at a time, not every frame as the TS does); `follow` sets
   the game's square again when the menus go.
3. **A group's pane sets go into the mesh made of its own plan** (`street.rs` `set_light`; R-17's, the smallest
   change there: one condition). The "bar across the town" FIX-P2-D left open, found: thin lines hanging between
   houses, dark glass by day and the windows' glow by night ([227, 192, 128]), and now and then a wall in another
   colour. A group planned again stays on the GPU as it was planned before until the new one is swapped in; when the
   hour turned meanwhile, `set_light` wrote the new plan's sets (`first`, vertices) into the old plan's pane mesh:
   its triangles then joined panes of different houses, and a set past the old mesh's end ran into the next mesh
   of the buffer (`Lot::side_rewrite` only `debug_assert`s the range). Which poses showed it depended on the
   order they were shot in and on nothing else: the base's pictures in the milestone's order are clean but for a
   few pixels, a build with another shader's text (a trial here) drew the lines at `town-centre-400`, `-783` and
   `-900`, the same build shot at those poses alone did not. Now the sets are written into the mesh whose key is the
   plan's (shown, or waiting for the swap), and with none yet they keep their state and go up with it.
   `street::tests::a_focus_moving_next_door_…_streaming_swaps_groups_whole` turns the hour while the new groups wait:
   without the condition it fails on `side_rewrite`'s assert.
4. **Contact shading leaves out what the pre-pass did not draw** (`wgsl/post/ao.wgsl`): a pixel at the cleared depth
   is unshaded whatever its taps find, so it is stored at once, without its 18 reads. The land, the lawn, the plants
   and the sky are not in the pre-pass: out of doors that is most of the picture. Exact (the CPU reference in
   `post::tests::medium_draws_its_chain` holds it) unless a thing stands within the 0.5 m radius of the far plane.
5. **The cull asks an instance's flags of a table of their own** (`gpu/instances.rs` `Instances::flags`, `mirror`;
   `wgsl/cull.wgsl` `flag_rows`, `let_in`): a word an instance, kept from the rows written since the last upload.
   `test` read the 64-byte row of every slot's instance, hidden or not; of the lot's core's slots some 97,000 are
   hidden instances' (woods past the reach, every tree's card: FIX-P2-D's open point). Now a hidden instance, or one
   without the view's flags (the sun's and the lamps' views), costs a word. Exact:
   `gpu::measure::tests::a_change_rewrites_its_region_…` hides instances between frames and holds the GPU's lists to
   the CPU's cull.

## Shared code touched (for the merger)

`gpu/cull.rs` (`Inputs::flags`, the test step's bindings), `gpu/instances.rs` (`flags`, `mirror`), `gpu/mod.rs`
(`upload` mirrors and flushes the flags; `inputs`, `bytes`), `plants.rs` (`whole`), `world/watch.rs` (`overview`,
`SHADOW_DISTANCE`), `app/src/main_loop/lot_view.rs` (two places: `plants.whole`, the square in `roam_frame`), and in
P2-FAR's `street.rs` the one condition in `set_light` (item 3) with its step in `street/tests.rs`. Nothing in
`gpu/draws.rs`, `gpu/meshes.rs` or `lot.rs`.

@@MEASURES@@

## Open points

@@OPEN@@
