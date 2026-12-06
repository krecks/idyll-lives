# FIX-P2-D The Medium frame against the GPU budget

Branch `p2fix/gpu-budget` (worktree `idyll-lives-worktrees/p2fix-gpu-budget`), on `feat/render-rs` 0de50968f (the P2
milestone check), `feat/render-rs` 5898d4046 (FIX-P2-A, B and C) merged in at the end (one conflict, the scene's maps
group in `pipelines.rs`). Not a plan row: `render-plan/p2-parity.md` left the Medium frame at 3.03 / 3.21 / 4.37 ms
(day / night / wide) against `gpu-budget.md`'s 2.4 / 2.7 / 2.6. Result files (git-ignored) in `bench-results/p2d/`:
`sites/` (a build's `web/.rs` each, so two builds are measured in turn in one session: `base` the milestone, `rF` this
package on it, `rB` and `rM` the same pair after the merge), `F-*`, `F3-*`, `G-*` (the final pairs), `M1-*` to `M3-*`,
`X*`, `S-*`, `T-*` (the trials), `shots/` (`final`, `merged`: all 36 poses; `l-*`, `t-*`: the trials' pictures).

**Result: partial.** Three cuts are in; the frame is **2.96 / 3.13 / 4.05 ms** (day / night / wide; the milestone's
build in the same session: 3.07 / 3.25 / 4.37). The budget (2.4 / 2.7 / 2.6) is not met, and what is left is not a
small cut (below). After the merge the same pair gives 3.05 / 3.14 / 4.07 against 3.10 / 3.25 / 4.34. Every one of
the 36 poses keeps its place against the TS (35 inside on the merged tree): the town poses are the milestone's
pictures, the play poses within 0.02 of 255 and 0.1 % of pixels of them, the two wide poses 0.06 and 0.3 %.

## What was built

1. **The lawn's blades are lit at their vertices** (`wgsl/grass.wgsl` `blade_shown`; `pipelines.rs`: the sun's map,
   its sampler, the maps' sampler and the clouds' map are in the vertex stage of the scene's maps group too). The
   fragment stage only passes the colour on. A blade is a pixel or two wide and at most a hand high; with 4 samples a
   lawn pixel shades two or three blades, and the blades' vertices are about a third of those fragments. The TS lights
   per fragment. Main pass 1.95 → 1.83 ms in the play view (by night 1.97 → 1.83); pictures: at most 0.02 of 255
   and 0.1 % of pixels over 8 against the build before (`sky-day`), every other play pose 0.01 or less.
2. **A street model's copy past 100 m from the eye draws its far version, out of the town view** (`street.rs`
   `FAR_EYE`, `show_models`, `Street::frame` takes the eye; `OnGpu.at`: where each copy stands). Only for the models the
   TS's rule gives a far version at all (drawn group by group, P2-PARITY's `regroup`), copy by copy, chosen again when
   the eye moved 4 m. Not the TS's rule: it asks the camera's target alone (a group of 128 m further than 100 m from
   it), so from an eye 80 m off every copy within 100 m of the target (and up to 280 m: whole groups) is drawn in
   full. From the play camera a far version is never larger on screen than the TS already shows one. The wide
   view: main 2.83 → 2.61 ms, pre-pass 0.60 → 0.54; `wide-day-0` 0.66 → 0.68, 1.0 → 1.1 % against the TS,
   `wide-night-45` 0.51 → 0.55, 0.4 → 0.6 %; no play pose changes.
3. **The pre-pass draws from the main view's lists** (`gpu/draws.rs` `Draws::share`, `lot.rs`: view `PRE` is off in
   the cull). It was culled as a view of its own with the main view's planes: every slot tested twice. Pixel-exact
   (shot by itself at `town-centre-150-day` and `-night`: 0.00, 0.0 %). The compute pass does not get shorter by it
   (below), so this is tidiness, not a cut.

`lot.rs` `Lot::side_flips` (how many side instances were flipped since the last upload) is new, for `Street::frame`'s
answer.

## Shared code touched (for the merger)

`gpu/draws.rs` (`share`, 8 lines), `lot.rs` (`share(PRE, MAIN)` on both cores, the pre-pass' view off, `side_flips`),
`pipelines.rs` (four entries of the scene's maps group visible to the vertex stage), `wgsl/grass.wgsl` (R-14's),
`street.rs` and `street/tests.rs` (R-17's: `frame`'s signature, `show` takes the eye, `show_models`),
`app/src/main_loop/lot_view.rs` (two lines: the eye handed to `Street::frame`, None in the town view).

## Measures

M3 Pro, Chromium 1248, 1920 × 1080, Medium, village save, residents on, `--throughput`, `thread=main`, release bench
builds, the milestone's build (`sites/base`) and this one (`sites/rF`) in turn, two rounds (12 s warm-up, 12 s), only
while no other browser ran (a run during which one started was thrown away and run again). Own time by pass, ms a
frame; the frame the median, each round in brackets:

| scenario | build | frame | fps | compute | prepass | contact | main | bloom | present | CPU ms | `sun still`, share of frames |
|---|---|---|---|---|---|---|---|---|---|---|---|
| orbit-day | milestone (0de50968f) | **3.07** (3.04, 3.10) | 325 | 0.39 | 0.24 | 0.32 | 1.95 | – | 0.11 | 2.02 | 4 % |
| orbit-day | this package | **2.96** (2.98, 2.95) | 338 | 0.38 | 0.25 | 0.33 | 1.83 | – | 0.11 | 1.98 | 4 % |
| orbit-night | milestone | **3.25** (3.23, 3.26) | 305 | 0.38 | 0.24 | 0.33 | 1.97 | 0.17 | 0.11 | 2.12 | 6 % |
| orbit-night | this package | **3.13** (3.13, 3.13) | 318 | 0.39 | 0.25 | 0.32 | 1.83 | 0.16 | 0.11 | 2.03 | 4 % |
| wide | milestone | **4.37** (4.39, 4.34) | 237 | 0.42 | 0.60 | 0.34 | 2.83 | – | 0.11 | 3.12 | 4 % |
| wide | this package | **4.05** (4.07, 4.04) | 246 | 0.41 | 0.54 | 0.34 | 2.61 | – | 0.11 | 3.04 | 5 % |

(A first round of orbit-night, 3.38 against 3.49, ran while a build of this package's own did: every pass of it 5 %
long. Left out; `F-*-orbit-night-1`.)

Against the budget (2.4 / 2.7 / 2.6): 2.96 / 3.13 / 4.05. By pass, orbit-day (budget): `compute` 0.38 (0.25),
`prepass` 0.25 (0.18), `contact` 0.33 (0.30), `main` 1.83 (1.30), `present` 0.11 (0.13); wide: `prepass` 0.54,
`main` 2.61.

**After the merge** (`feat/render-rs` 5898d4046: FIX-P2-A, B and C; `sites/rB` against `sites/rM`, the same way,
one round):

| scenario | build | frame | fps | compute | prepass | contact | main | bloom | present | CPU ms | `sun still`, share of frames |
|---|---|---|---|---|---|---|---|---|---|---|---|
| orbit-day | `feat/render-rs` 5898d4046 | **3.10** (3.10) | 341 | 0.38 | 0.25 | 0.32 | 1.97 | – | 0.11 | 2.03 | 4 % |
| orbit-day | this package merged | **3.05** (3.05) | 328 | 0.38 | 0.25 | 0.33 | 1.88 | – | 0.12 | 2.20 | 6 % |
| orbit-night | `feat/render-rs` 5898d4046 | **3.25** (3.25) | 317 | 0.40 | 0.25 | 0.32 | 1.96 | 0.16 | 0.11 | 2.23 | 6 % |
| orbit-night | this package merged | **3.14** (3.14) | 302 | 0.38 | 0.25 | 0.32 | 1.84 | 0.17 | 0.11 | 2.29 | 6 % |
| wide | `feat/render-rs` 5898d4046 | **4.34** (4.34) | 239 | 0.43 | 0.60 | 0.34 | 2.81 | – | 0.11 | 3.11 | 6 % |
| wide | this package merged | **4.07** (4.07) | 246 | 0.41 | 0.54 | 0.33 | 2.62 | – | 0.11 | 2.94 | 3 % |

The 36 poses on the merged tree (`shots/merged`, against the TS): 35 inside the agreed difference, `town-day` (the
menus' town, FIX-P2-B's) outside at 5.96, 20.1 %. Against the merged base's own pictures (`shots/merged-base`) this
package moves `wide-day-0` 0.06, 0.3 %, `wide-night-45` 0.05, 0.2 %, `sky-day` 0.02, 0.1 %, and nothing else past
0.015 of 255.

- **CPU**: the client thread's time a frame is the same within the runs' spread of 0.2 ms (2.02 → 1.98 ms in the
  play view, 3.12 → 3.04 wide; after the merge 2.03 → 2.20 and 3.11 → 2.94; with no vsync it is mostly waiting on the
  GPU). The eye's rule looks at each copy of the nearer groups when the eye has
  moved 4 m: a distance a copy, an instance row written where a copy changes. A still caster changing version has
  the sun's still map drawn again, as any hidden caster does: `sun still` in 5 % of the wide orbit's frames against
  4 % (the eye moves 4.5 m/s there).
- **wasm**: the bench client 11,129,608 → 11,134,146 bytes (+4.5 KB).
- **Pictures** (`shots/final`, the 36 poses of `p2-parity.md` in the milestone's order, Medium, Soft, `nosims`,
  headless, Chrome's WebGPU with no validation message; against the milestone's TS pictures
  `three/bench-results/rs-p2/shots/ts` and its rs pictures). The same 30 inside and 6 outside as the milestone's own
  numbers (`metric.tsv`). What moved at all (mean of 255, pixels over 8):

  | pose | milestone against the TS | now against the TS | now against the milestone's picture |
  |---|---|---|---|
  | `wide-day-0` | 0.66, 1.0 % | 0.68, 1.1 % | 0.06, 0.3 % |
  | `wide-night-45` | 0.51, 0.4 % | 0.55, 0.6 % | 0.05, 0.2 % |
  | `sky-day` | 1.30, 3.5 % | 1.30, 3.5 % | 0.02, 0.1 % |
  | `street-day`, `day-north-13` | 0.98, 1.3 %; 1.09, 1.9 % | 0.98, 1.4 %; 1.09, 2.0 % | 0.01, 0.0 % |
  | the other play, ref, sky, up and water poses | | the same to 0.01 | 0.00 to 0.01, 0.0 % |
  | every `town-*` pose | | the same | 0.00, 0.0 % |

  Looked at: `wide-day-0` whole and its most changed part enlarged beside the TS and the milestone's (the trees
  past the second street are their far versions now: the same shapes at that size), the lawn of
  `play-day` enlarged beside both (the blades cannot be told apart), the town poses at 150 m day and night.

- **Tests** (before and after the merge): `cargo test -p client-render` (210 lib and the rest pass;
  `only_a_model_drawn_group_by_group_has_its_far_version_far_off` now also holds the eye's rule: near from 10 m over
  a bench, far from 101 m over it, the target's rule alone in the town view; `post::tests::medium_draws_its_chain`
  holds the shared pre-pass: the ball's foot is shaded), `cargo test -p client --features bench`; clippy
  `-D warnings` on `client-render` (native, all targets) and `client-render` + `client` (wasm32, with and without
  `bench`); `cargo client-loader --bench` builds; every picture above is Chrome's WebGPU. No TS test is assigned
  (`tests.md`).

## What was tried and not kept

| Trial | Measured | Why not |
|---|---|---|
| The cull in three dispatches (`test` counting its chunk in workgroup memory, `base` and `scatter` in one: `place`) | compute 0.41 to 0.43 against 0.37 to 0.39 (two rounds, one session); 0.51 against 0.38 wide | slower; the CPU's reference held it (native tests) and the pictures were right |
| Far versions at 60 m from the eye | wide: main 2.52 against 2.60 at 100 m, pre-pass 0.50 against 0.54 | 0.1 ms for far versions larger on screen than the TS shows any |
| Far versions everywhere (the bound: `FAR_MODELS` −1) | wide: main −0.34, pre-pass −0.10; play: nothing | the bound: the wide view's full-detail copies are 0.44 ms at most, not 0.72; `day-north-13` goes to 4.18, 10.2 % with it (not looked at: alphabetical order, see the bar below) |
| The eye's rule in the town view too | not timed | `town-centre-150-day` 0.86, 2.0 % → 1.43, 4.7 % against the TS and `-night` 0.45, 0.6 % → 0.65, 1.9 % (the two shot alone): every copy is past 100 m there, and far versions differ from full ones at that size |
| The blades without any light (the bound of what lighting them elsewhere can win) | main 1.88 against 1.94 to 2.00 | the bound; lighting at the vertices gets about that |

## The compute pass: what it is not

`compute` is 0.38 to 0.40 ms against the budget's 0.25, and none of the cull's work that was taken away made it
shorter. One session each, play view, own time of the pass:

| Build | compute |
|---|---|
| as merged (two views culled: main, pre-pass) | 0.41 |
| the pre-pass' view off (one view) | 0.40 |
| `scatter` left out every second frame (the lists a frame old) | 0.39 |
| the cull's five dispatches run four times a frame | 1.09 |
| three dispatches in place of five | 0.41 to 0.43 |
| `test` left out, or `scatter`, or all five (nothing is drawn then: main 0.25) | 0.16 to 0.17 |
| `nonature` (no plants: 118,000 instances fewer; no blades' cull) | 0.24 |
| `nograss` (the blades' cull stays) / `nosims` / `noao` | 0.37 / 0.43 / 0.41 |

In the main view of the play pose 216 of the lot's core's slots are seen (in 26 of 8,192 words; 96,774 slots are
hidden instances': the far woods past the reach and every tree's card) and 162 of the street's core's. So the pass'
time is not the views (one or two: the same), not `scatter` (every second frame: the same), not the number of
dispatches (three: no shorter), yet a whole second cull costs 0.23 ms and the plants' instances 0.13. What fits all
rows: `test`'s reads (a slot's row and its instance's, 80 bytes a slot, over every slot whatever is hidden or seen)
while the frames before are still being shaded (with no vsync the client runs frames ahead of the GPU: FIX-P2-A's
finding); a second view reads the same rows again from the cache. **Not shown**: the one trial that would show it
(`test` every second frame) ran while another agent's bench did (0.43, against 0.50
for the build beside it in another such run).

## Different from the task

1. **The budget is not met**: 2.96 / 3.13 / 4.05 against 2.4 / 2.7 / 2.6 (0.11, 0.12 and 0.32 ms taken off).
2. **`compute`** was not cut (above). **`contact` in the town view** is as R-18 left it (off at the full view, faded
   by the blend, as the TS): the three budget views are not town views, nothing to cut there.
3. The wide view's copies are worth 0.44 ms at most (all far), not the 0.72 the task names; 0.28 of it is in.
4. Other agents' benches ran on the GPU most of the session (three at a time at the worst). Every number here is from
   a run during which no other timing run was going (trials) or no other browser at all (the final pair); the
   trials are single runs of 8 s unless said, good to about 0.03 ms a pass.

## Open points

- **A bar across the town, in the milestone's build too** (not this package's; found here). With the 36 poses shot
  in alphabetical order (the town-centre poses after the street poses, not after the wide ones as the milestone
  shot them) `town-centre-150-day` and `-night` show a dark bar some 10 px wide and hundreds long over the playground
  west of the centre, glowing and bloomed by night: 2.93 of 255 and 4.7 % of pixels against the milestone's own
  picture, with the milestone's build (`shots/l-base`) and with this one alike. Not there in the milestone's order,
  nor when the two poses are shot alone: it depends on what was drawn before (the lots focused, the groups streamed).
  Not found. To compare with the milestone's pictures, shoot in its order (`three/bench-results/rs-p2/shots.sh`).
- **The blades' 0.3 ms** still: the vertex stage works a blade out seven times (R-14's open point: once, in
  compute).
- **The cull over hidden instances**: 96,774 of the lot's core's slots belong to hidden instances and are read every
  frame. The plants as a region a square whose slots are written only while the square is shown (today: one region,
  hidden copy by copy) would take them out of `test`; whether `compute` follows is the row missing above.
- **The land's shader** (half the picture; every one of the 16 textures a stage may sample bound since FIX-P2-C) and
  the street's draws are the rest of `main`'s 0.5 ms over; **the pre-pass** in the wide view (0.54 against 0.18) is
  the street's houses and props drawn a second time (and since FIX-P2-B the signals' heads: its open point, the same
  rule as `FAR_EYE` would do for them).
- At 120 m of radius, where the town view begins, the copies past 100 m from the eye change back to their full
  models at once (the TS's rule from there). Not seen in a picture (no pose crosses it); a fade or the far versions
  kept through the town view once the TS's pictures are no longer the measure.
- Low and High were not measured or shot; Firefox and Safari not run.

## How to check again

```
cargo test -p client-render --lib -- street post grass
cargo client-loader --bench      # web/: vite --port P; three/web/.assets/out served with CORS on port Q
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets medium --scenarios orbit-day,orbit-night,wide --scene village --throughput --warmup 12 --runs 2 --extra 'thread=main&opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --shots <rs> --scene village --poses <the 36 of p2-parity.md> --presets medium --headless --diags nosims --extra 'look=soft&opt=http://localhost:Q/'
```

Two builds in one session: keep each build's `web/.rs/{rs,assets}` aside and copy one in before each run
(`bench-results/p2d/gpu.sh`, `pair.sh`).
