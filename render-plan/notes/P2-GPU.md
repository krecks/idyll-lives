# P2-GPU The open P2 points: GPU time, the kerb line, the overview

> Started by Fable (stopped by the owner 2026-12-01 00:20 before its final checks, `197a545b0`); finished by Opus the
> same day: `feat/render-rs` (e5564bf41) merged in, nothing in the code changed after that, every check run again on
> the merged tree (below).

Branch `p2fix/gpu-budget` (worktree `idyll-lives-worktrees/p2fix-gpu-budget`), on `feat/render-rs` d01b5751c. Not a
plan row: the P2 points `render-plan/p2-parity.md` left open after FIX-P2-A to D (the Medium frame against
`gpu-budget.md`, the overview's picture, the dark line along road edges in the town view, gates and parked rides).
Built and measured on this Mac (M3 Pro, Chromium 1248, 1920 × 1080). Result files (git-ignored) in
`bench-results/p2gpu/`: `builds/` (a build's `web/.rs` each: `base` the branch point, `f1` this package, `x` the
experiment build), `t/` (the timing runs), `shots/f1`, `shots/f1-lh` (the pictures), `ab.py` (the runner, below).

**Result: partial.** Every check passes and no picture got worse; four of the five points are done: the dark kerb
line is gone, the overview went from 5.96 / 20.1 % to 3.59 / 9.9 %, the "bar across the town" is fixed, and contact
shading and the cull are a little cheaper. **The Medium GPU budget is not met** (3.0 to 3.2 / 3.3 / 4.0 ms against
2.4 / 2.7 / 2.6; about 0.05 to 0.1 ms won). **The overview stays outside the line** (3.59 / 9.9 % against 2 / 5 %).
**Gate swings and parked rides are still missing** (not started: below).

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

## Checks (merged tree, 2026-12-01)

- `cargo test -p client-render -p client`: all pass (render 239, client 5, the rest of its suites).
- `cargo clippy -p client-render -p client --all-targets -D warnings`, and the same for `wasm32-unknown-unknown`:
  clean. `cargo build -p client --target wasm32-unknown-unknown`: builds.
- `tools/bench/rs-fit.mjs` on a `--dev --bench` build: **46/46**, no WebGPU message, panic or mirror error.
- `client_bg.wasm` (release bench build): 21.4 MB raw, 7.3 MB gzip (budget 30 / 10).
- Pictures: every shot taken in headless Chromium's WebGPU, no validation message in the logs.

## Pictures (Soft, nosims, against the TS's `rs-p2b` shots; mean of 255, % of pixels over 8)

Medium, all 36 poses: 35 inside the line, as at the base, and the same or better at every pose (against the branch point's 36, `shots/base.tsv`). The ones that changed
(`base2` = `feat/render-rs` e5564bf41 built here, `g` = this branch):

| pose | base2 | g |
|---|---|---|
| `town-centre-400-day` | 0.98, 2.9 % | 0.88, 2.1 % |
| `town-centre-783-day` | 1.04, 3.0 % | 0.93, 2.6 % |
| `town-centre-900-day` | 1.02, 3.0 % | 0.93, 2.7 % |
| `town-home-400-day` | 0.96, 2.7 % | 0.83, 1.8 % |
| `town-day` (overview) | 5.96, 20.1 % | **3.59, 9.9 %** (outside) |
| `play-day` | 1.04, 2.5 % | 1.04, 2.5 % |

Low and High (`play-*`, `wide-*`, against `ts-lh`): all inside but Low `play-day` (1.29, 5.3 %), which was outside
before this package too (P2-PARITY); unchanged here. Files: `bench-results/p2gpu/shots/{g,g-lh,base2}.tsv`.

**What is left of the overview** (`town-day`, 9.9 % over 8): about 2.1 points and 1.2 of the mean are the lots'
paving (squares, yards, drives) that the Rust overview draws and the TS's does not: `overview.ts` lays
`pavingLayers(world, null)`, with no ground, at height 0, under the village's land, so the TS's menus' town shows
grass where its game shows the squares (`town-centre-400-day` has them in both). That is a TS fault and was not
copied. The rest (rows 430 down) is the viewed house drawn as the cutaway (the TS: whole), drives and front paths
half under the TS's land, and small differences on thousands of roofs and trees at that distance.

## GPU time (full clock: `render.mjs --throughput`, `thread=main`, 1920 × 1080, the least GPU p50 of the runs)

The machine was shared with other agents' browsers for most of the session (P2-FAR's and others'): the runs marked
`?` had another browser up; `ab.py` alternates the two builds run by run, so both sides saw the same load.
`base2` is `feat/render-rs` built here, `g` this branch.

| preset | scenario | base2 | g | g by pass (own ms): compute · prepass · contact · main · bloom · present |
|---|---|---|---|---|
| medium | orbit-day | 3.19 to 3.22 | 3.12 to 3.17 (2.99 alone, quiet) | 0.37 · 0.28 · 0.27 · 1.92 · – · 0.12 |
| medium | orbit-night | 3.38 | 3.27? | 0.40 · 0.29 · 0.27 · 2.00 · 0.23 · 0.11 |
| medium | wide | 4.09? | 4.02? | 0.38 · 0.56 · 0.27 · 2.68 · – · 0.11 |
| low | orbit-day | 2.11 | 2.05 | 0.32 · – · – · 1.49 · – · 0.15 (compose 0.09) |
| low | orbit-night | 2.21? | 2.21? | 0.35 · – · – · 1.50 · 0.16 · 0.13 |
| low | wide | 2.50? | 2.43 | 0.31 · – · – · 1.90 · – · 0.13 |
| high | orbit-day | 3.18? | 3.07? to 3.29 | 0.43 · 0.31 · 0.28 · 2.11 · – · 0.13 |
| high | orbit-night | 3.34 | 3.22? | 0.38 · 0.28 · 0.27 · 2.01 · 0.17 · 0.11 |
| high | wide | 4.19? | 4.16? | 0.38 · 0.54 · 0.27 · 2.85 · – · 0.11 |

What changed: `contact` 0.33 to 0.36 → 0.27 (item 4), `compute` 0.41 to 0.43 → 0.37 to 0.38 (item 5); the rest within
the drift. The TS village for scale: 4.58 / 4.77 / 5.99 (P2-PARITY).

**Where Medium orbit-day's time goes** (toggles on `g`, one quiet stretch, frame 2.99 ms):

| off | frame | saves | where |
|---|---|---|---|
| contact shading (`noao`) | 2.52 | 0.47 | prepass 0.28 + contact 0.27, main +0.12 without the depth |
| MSAA (`noaa`) | 2.58 | 0.41 | main 1.92 → 1.55: four samples on the grass and leaves (P1's lot: 0.08) |
| plants (`nonature`) | 2.59 | 0.40 | main −0.29, compute −0.11 |
| lawn blades (`nograss`) | 2.66 | 0.33 | main −0.27 |
| sun shadows | 2.81? | 0.18 | main |
| the town, its ground, its buildings, clouds | 2.95 to 3.01 | under 0.05 each | |

So the 0.6 ms over the budget is in the lot's own grass, plants, MSAA over them and contact shading, not in the town
P2 added (`notown`: nothing). Every one of them is a picture the TS draws too; none can go without leaving the line.

## Gates and parked rides

Not done. Gate swings live in the street's chunks (`street.rs` `town_gates`, the `shortcut:` there): moving a
leaf's vertices is the street mesh grouping P2-FAR owns, and the task kept this package off it. Parked rides need
the residents' `ridden` / `parked` state (`client_scene` has it, `Life` lacks the accessors) and the ride models
loaded with the street's (FIX-P2-B's list); with `nosims` + `freeze` nothing is ridden, so no parity pose shows it.

## Open points

- **Medium GPU budget** (3.0 / 3.3 / 4.0 against 2.4 / 2.7 / 2.6). Where to look next, by the toggles above: MSAA
  over the lawn blades and leaves (0.41 ms: alpha to coverage, or blades resolved without four samples), the lawn's
  blades (0.33) and plants (0.40) in `main`, the wide view's pre-pass (0.56 against 0.18: what it draws past the lot),
  and contact shading at half size (0.55 for both passes). Each changes the picture and has to be judged against the
  line. Or the budget is read again: it was set on the lot alone, before grass and plants were drawn.
- **Overview**: the paving (a TS fault, kept out on purpose; the owner may choose to copy it), the viewed house whole
  (`townWhole`, R-05 / R-18), drives under the TS's land.
- **Gate swings, parked rides**: above; after P2-FAR merges, or with P3's riders.
- Low `play-day` 5.3 % (unchanged, from before).
- Timings on a shared machine: one fully quiet A/B round of the nine cells is still worth taking.
