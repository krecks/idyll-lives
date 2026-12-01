# P2-FAR The town view's draws: the street's meshes joined from far off

> Started on Fable, stopped by the owner on 2026-12-01 at 00:20 before its final checks (9542ad9ce). The owner wanted
> Opus to finish it. Opus merged `feat/render-rs` (e5564bf41) in, read the diff and changed no code. It built **base**
> again on top of that merge, re-ran every check and every measure below, and filled in these notes. All numbers
> here are from that second pass.

Branch `p2fix/far-draws` (worktree `idyll-lives-worktrees/p2fix-far-draws`), from `feat/render-rs` 7e3d8f502, `feat/render-rs` e5564bf41 merged in.
FIX-P3-H's open points 1 to 3 and its level bounds. M3 Pro, Chromium 1248 headless on the real GPU (Playwright
1.64.1), the release bench build (`cargo client-loader --bench`, built on the M1 by `m1-wasm.sh`), this worktree's own
Vite server on port 5946 and its file server on 5947 (`web/.assets/out` copied from `three`), one browser at a time.
Other agents built and ran browsers on the same machine and GPU the whole time (load average 6 to 130 in the first pass, 14 to 34 in the second): each build's
`web/.rs` was kept aside (`bench-results/far/builds/`) and the builds measured in turn, the least taken. All measures
were taken here; the native tests and clippy ran on the M1 (`m1-run.sh`).

Builds named below: **base** (`feat/render-rs` e5564bf41 with the census fix from section 5, which changes no
draw; built in a detached worktree `p2fix-far-base`, since removed. Its 26 pictures match 7e3d8f502's base pixel
for pixel), **final** (this branch with the merge, b4fbef6ed's code).

**Result: partial.** The town view at 783 m on High issues **910 draws a frame where it issued 2,802** (the TS:
about 1,050), the same picture; the plan's 250 is **not met**, and section 3 says what the rest is and whose. The
frame is no faster or slower for it on the GPU (within the runs' spread, section 4). FIX-P3-H's other points: the
bundles' looks are skipped while the view has not moved far enough to matter, the level bounds are gone (they could
cut nothing: no mesh of the game has levels), `centre:60` is at 690 draws (812 before; the TS 720), and the sun's map every
other frame is the preset's rate, kept.

## 1. What was built

**One mesh a kind and set of flags, not one a draw name** (`street.rs` `upload`). A group's parts were merged by draw
name (a house part's name, the sidewalks, the props, each ground layer and material: the TS's meshes, one a
material) and each cut by 32 m square. A surface is a slot a vertex here, so the names need no draw each: a group's
parts are now merged by kind and instance flags (shown, casts, in the lamps' light), in the names' order. That
alone takes the squares' draws from one a name and square to one a kind, flag set and square, from near too.

**A square is a run of the whole mesh's triangles** (`street.rs` `cut`, `gpu/meshes.rs` `Meshes::add_run`,
`lot.rs` `Lot::side_runs`). `split` made a mesh a square with its own vertices and indices. `cut` puts the merged
part's triangles in the squares' order and says each square's run of indices; the part goes up once, whole, and
each square is a mesh row over its run (the whole mesh's base vertex, a part of its index range, its own sphere:
48 bytes, no vertex or index twice). The whole mesh and its squares are instances of the same region, one or the
other hidden.

**Whole while every square is in view, else by square** (`Street::join`, each frame the main view has moved, by
its planes as last drawn; `Cut::whole`). A group whose cut meshes' squares are all in the main view (their spheres,
the cull's own test) shows the whole meshes: every square would be a draw, and no triangle more is drawn. Any other
group shows its squares. Once whole, a group stays so until a square is 8 m out of the view (`JOIN_SLACK`), so a
view that sways does not flip it. The other lots' gates are one mesh for the town (293 squares by FIX-P3-H's count,
a few hundred triangles each): whole once a quarter of the squares are in view (`JOIN_GATES`), where a draw a square
costs more than the squares out of view do, drawn. The same triangles either way, in the same order (the whole mesh
is in the squares' order), so nothing shows at the switch; the sun's map is not told (`Lot::side_swap`: its still
picture stands). The pools are never cut (they are hidden by the hour).

**The bundles' looks** (`gpu/draws.rs`, FIX-P3-H's open point 3). A bundle keeps how far outside the view the
nearest batch it left out lay when it was last looked at (`Bundle::slack`, 16 m at most), and is looked at again
only once the view's planes have moved that far over its region (`shift`: for each plane what its distance to the
region's centre changed by, and its normal's turn times the region's reach; a batch's reach into the view changes
by no more: test `bounds_in_a_region_reach_no_further_in_than_the_planes_have_shifted_over_it`). Before, every
bundle of a moving view tested every batch in every frame. A region with an endless sphere (the movers', the
signals', the gates') is looked at whenever the view turns, as before.

**The level bounds are gone** (`chosen_at`, `Bounds::centres`, `chosen`, `within`, and `View::lod` out of what a
bundle fits). They left out the batches of a mesh's levels not drawn at the view's distance. `Meshes::link` has no
caller but a test: no mesh of the game has a far level (the street's models have their far versions as hidden
copies, the trees' cards are instances of their own), so they could cut nothing, and FIX-P3-H measured that they
did not. A mesh's levels are again a batch each with a slot an instance, should one be linked.

**What was tried and taken back out.**

- *Whole from 160 m off, in view or not* (by the eye's distance from the group, 24 m of slack): the fewest draws
  (400 m 798, `town-day` 1,049 against 1,027 and 1,199 now), but a group across the view's edge is then drawn
  whole, its squares out of view too. At `town-day` on High that cost 0.5 to 0.9 ms of the main pass (its own GPU
  time in three rounds in turn: base 8.62, 8.44, 9.61; this rule 9.35, 8.96, 9.47; whole only in view 8.54, 9.14,
  8.46): the 1,900 commands gone at 783 m are worth about 0.25 ms, the triangles out of view more. Taken out.
- *Every group's model copies in one region for the town* (a mesh's copies one draw; on the distance rule above):
  783 m 910 → 657, 400 m 798 → 599, `town-day` 1,008 → 778; but the play camera 774 → 895 and 177 of its main
  view's 465 commands empty: a
  batch's bounds are a box round all its copies, so every view (the pre-pass, the mirrors, the sun's square) issues
  every model's command. Taken out; open point 2 says what would keep both.

## 2. Draws

`bench-results/far/census.mjs`: one page a preset, each pose held and settled, `__bench.counts(120)` and
`__bench.draws()`; residents off (`diag=nosims`), `look=soft`. Draws a frame, every view:

| pose | Medium base | Medium final | High base | High final | High main view, commands base → final |
|---|---|---|---|---|---|
| `town-centre-783-day` | 2,807 | 910 | 2,802 | **909** | 2,779 → 888 |
| `town-centre-400-day` | 2,441 | 1,027 | 2,441 | 1,027 | 2,419 → 1,006 |
| `town-home-400-day` | 1,988 | 980 | 1,987 | 981 | 1,964 → 955 |
| `town-centre-150-day` | 2,190 | 1,852 | 2,191 | 1,852 | 1,226 → 1,057 |
| `orbit-day-0` | 794 | 704 | 835 | 763 | 453 → 409 |
| `orbit-day-20` | 805 | 707 | 853 | 786 | 431 → 409 |
| `wide-day-0` | 1,511 | 1,328 | 1,504 | 1,330 | 839 → 759 |
| `town-day` | 2,821 | 1,193 | 2,823 | 1,199 | 2,806 → 1,181 |

(`census-base2/`, `census-final/`.)

The main view at 783 m on High, commands issued (all but 11 draw something), before → after:

| | base | final |
|---|---|---|
| the street's parts: `Opaque` | about 1,220 | about 105 (three flag sets a group) |
| `House` (the neighbours' houses, their panes) | 771 | 78 |
| `Contact`, `Glow`, `Decal` | 102, 28, 14 | 19, 29, 12 |
| the street's models, a mesh a group: `Opaque` | about 130 | about 130 |
| `Foliage`, `Trunk`, `Leaves`, `Glass` | 76, 74, 30, 10 | 76, 74, 30, 10 |
| the lot's core: the land's tiles (`Ground`) | 130 | 130 |
| the viewed lot's own things (`Opaque` 121, `Contact` 34, `House` 16, glass 17, the rest 8) | 196 | 196 |
| **main view** | **2,778** | **888** |

(`Opaque` is 1,347 → 234 commands with 1,732 → 624 instances. Its split between parts and models is from the trial
with the models in one region, section 1: 135 `Opaque` commands there, 99 fewer, and `Foliage` 14, `Trunk` 16,
`Leaves` 7, `Glass` 1.)

`steps.mjs` (village, Medium, 600 frames of 1 tick, two runs a pose in a page):

| pose | base draws | final draws | base hash | final hash | main view live/issued, base → final | pre-pass | sun map draws a frame |
|---|---|---|---|---|---|---|---|
| `home:24` | 722 | 660.5 | 99b4012d | 94adfbad | 299/398 → 275/369 | 207/275 → 183/246 | 27.8 → 26.4 |
| `centre:60` | 812.3 | **689.9** (TS 720) | 3762ef7f | 977847b1 | 317/451 → 273/393 | 228/316 → 183/257 | 39.5 → 34.2 |
| `centre:24` | 359.5 | 309 | 3626b151 | 30e8a56d | 137/211 → 116/187 | 91/132 → 70/108 | 11.1 → 8.6 |

Both runs of every pose give the same hash on each build. The hashes change because the hash covers the draw counts,
and those fell. The pictures did not change (section 5). 600 frames took 3.2 to 4.3 s on both builds.

## 3. Why not 250

888 commands in the main view, each drawing something. By what they are:

1. **The lot's core, 326**: the land is one mesh a tile (126 in view), and the viewed lot's own things are drawn in
   full from 783 m (196 commands for a house of about 12 pixels). Neither is the street's (`ground/*`, `contents.rs`,
   `lot.rs`): tiles joined far off as the street's squares are now (`Meshes::add_run` serves any mesh whose
   squares are runs of one index range), and the lot's indoor things left out of the full town view, would take
   about 250 off.
2. **The street's models, about 320**: a batch is a mesh in a region, a region is a group, so a model's mesh is a
   command a group it stands in (36 groups). One region for the town takes 251 off in the town view (to about 70)
   and adds 120 commands from the play camera, most of them empty (section 1); it needs the copies in the town's
   region only while every group is far (the full town view), in their groups' otherwise.
3. **The street's parts, about 245**: 36 groups of up to 9 meshes (kind and flags). Fewer needs regions larger than
   a group far off (a mesh over several groups' index ranges: they would have to go up side by side) or flags that
   do not split a mesh (a view asks an instance's flags, so casting and not casting cannot share a draw).

So the plan's 250 batches for the whole town need all three, and would then stand at about 70 (the models), 80 (the
lot) and 245 or fewer (the parts): not reachable from the street alone.

## 4. Time

`render.mjs --client rs --throughput --warmup 12 --extra 'thread=main&opt=…'`, 20 s a run, base and final in turn,
three rounds; the least GPU frame of the rounds (all rounds in brackets), that run's draws, the least CPU and the
most frames a second. `783 m` and `400 m` are `--scenarios wide` with `radius=783|400`, `town-day` the new
`--scenarios town-day` (`cam=town&hour=16.5`).

Three rounds in turn (base, final; base, final; final, base), load average 16 to 34:

| pose, preset | GPU ms base | GPU ms final | CPU ms base | CPU ms final | fps base | fps final | draws base → final |
|---|---|---|---|---|---|---|---|
| 783 m Medium | 8.81 (8.84, 8.81, 8.87) | 8.54 (15.67, 9.58, 8.54) | 7.36 | 7.60 | 116.5 | 118.0 | 2,696 → 863 |
| 783 m High | 8.94 (8.94, 10.54, 9.25) | 8.59 (13.34, 9.14, 8.59) | 8.10 | 7.98 | 113.4 | 113.8 | 2,701 → 881 |
| 400 m Medium | 8.22 (8.22, 8.44, 8.38) | 8.20 (9.52, 8.62, 8.20) | 6.62 | 7.03 | 123.8 | 122.5 | 2,251 → 1,040 |
| 400 m High | 8.40 (10.81, 8.67, 8.40) | 8.63 (8.63, 9.38, 9.21) | 7.44 | 7.77 | 118.4 | 116.4 | 2,246 → 1,045 |
| `orbit-day` Medium | 3.21 (3.21, 3.54, 3.23) | 3.29 (3.38, 3.44, 3.29) | 2.20 | 2.20 | 312.8 | 306.3 | 713 → 648 |
| `orbit-day` High | 3.36 (3.36, 3.62, 3.37) | 3.30 (3.71, 3.44, 3.30) | 2.24 | 2.17 | 311.3 | 315.0 | 737 → 669 |
| `town-day` Medium | 8.96 (9.08, 9.59, 8.96) | 8.77 (9.31, 8.77, 8.77) | 7.92 | 7.83 | 110.0 | 110.8 | 2,848 → 1,223 |
| `town-day` High | 9.19 (12.70, 9.19, 9.25) | 8.94 (9.15, 8.99, 8.94) | 8.22 | 7.69 | 110.8 | 111.4 | 2,848 → 1,219 |

(The CPU column is render.mjs's frame CPU on the main thread. Without vsync it includes the wait for the GPU, so
it follows the GPU column. `time-final.log`, `t2/`.)

Read: the GPU frame is the same within the runs' spread at every pose. It is 0.2 to 0.35 ms less at 783 m and
`town-day` and 0.1 to 0.2 ms more at 400 m High and `orbit-day` Medium, all inside the 0.3 to 1.6 ms that one
build's rounds vary by on this loaded machine. The 1,600 to 1,900 commands gone cost the GPU almost nothing, as
FIX-P3-H found: they all drew something, and their triangles are still drawn. The town view's frame is set by its
main pass's fill (7.7 to 8.2 ms of the 8.6 to 9), not by its commands.

## 5. Pictures

`render.mjs --shots` (frozen, residents off, `look=soft`), 13 poses on Medium and High: the town view from 783 m
(day, dusk, night), 400 m (centre, home) and 150 m, `orbit-day-0`, `-20`, `orbit-night-0`, `wide-day-0`, `play-day`,
`street-day`, `town-day`. base against final (`bench-results/far/metric.py`, the milestone checks' measure):

Every one of the 26 pairs (Medium and High × 13 poses) is within 0.03 of 255 on the mean, with at most 0.2 % of
pixels over 8. The largest: `high-orbit-day-0` 0.03 / 0.2 %, `medium-town-centre-150-day` 0.03 / 0.2 %,
`medium-orbit-day-0` 0.03 / 0.1 %, `high-play-day` 0.03 / 0.1 %. Fourteen pairs are 0.00 / 0.0 %, the town views
from 783 m (day, dusk, night) and `town-day` among them (`shots-final.txt`).

All 26 pairs are inside the line (mean ≤ 2 of 255, ≤ 5 % of pixels over 8) by a factor of 25 and more. base pictured
twice is the same to the pixel in all 26 (7e3d8f502's two sets, and either against e5564bf41's). What differs between base and final is single pixels on the edges of the
street's surfaces that lie in one plane with another (a window's frame on its wall, a fence on its footing, the
road's edge): within a kind the triangles are now drawn a square after another, each in the names' order, where
they were drawn a name after another, and of two triangles in one plane the first wins. Whole or by square the
order is the same.

The census' fix: `Draws::census` read a bundle recorded before its region's batches were last made (a view not
drawn since: the sun's still picture, a mirror between turns) by the old batches' places and panicked
(`draws.rs` index out of bounds) at the town view's poses; it now leaves such a bundle out.

## 6. FIX-P3-H's open points

1. **783 m**: sections 2 and 3.
2. **`centre:60`, 812 against the TS's 720**: **690 now** (section 2's steps table), under the TS's.
   The street's parts in fewer meshes take 58 commands off the main view, 59 off the pre-pass and 5.3 off the sun
   map's average.
   **The sun's map**: the Rust client draws the movers into it at the preset's `shadowRate` (30 a second: every
   other frame of a run at 60). The TS means the same (`sunShadows.ts`: `now - lastDraw >= 1000 / rate`), but a
   run's frames come at whole milliseconds, 16 or 17 apart, so two frames are 33 ms, short of 33.3, and it draws at
   every third: 20 a second. The Rust client's is the setting; kept (the movers' pass is 0.02 to 0.04 ms of the
   frame's GPU time).
   **The margin**: of the play camera's commands that draw nothing (High, `orbit-day-0`, final: 127 of the main
   view's 409, 92 of the pre-pass' 274, 320 of the two mirrors' 425), only 17, 17 and 0 are batches within the
   4 m margin outside the view (the census' `near`). Another 38, 29 and 4 have left the view since their bundle was
   recorded (`gone`: under the quarter that records it again). The rest (72, 46, 314) are batches whose box is in
   the view while the cull leaves none of their instances. With every view counted, the margin holds about 52 empty
   commands, not 220, so a narrower margin would save little and would record bundles again more often. Kept at
   4 m. The 220 were the empty commands of the main view and the pre-pass together, not the margin's.
3. **The orbit's CPU, 1.56 ms against 1.37**: `render.mjs --hud 1`, Medium, `orbit-day` at vsync, four rounds
   in turn. Base: 1.66, 1.82, 1.70, 1.79 ms. Final: 2.24 (in a run that held 108 fps, its p50 frame at 16.7 ms: a
   disturbed run), 1.95, 1.57, 1.55 ms. The least is 1.66 → 1.55, with draws 783 to 796 → 723 to 732. The bundles'
   skipped looks (`shift`, `slack`) and the fewer batches bring the orbit back to p3-check's 1.56 but not to
   rs-p3b's 1.37. On this machine and load the same base build reads 1.66 to 1.82, so the 1.37 cannot be judged
   here against a number measured on another day. The `orbit-day` throughput runs put the client's frame equal
   (2.20 / 2.17 against 2.20 / 2.24). `Street::join` itself costs a test of the view's planes against each group's
   squares' spheres in each frame the view moves. It is not timed apart.
4. to 7.: not looked at.

## Shared code touched

- `crates/client/render/src/gpu/meshes.rs`: `Meshes::add_run`, `runs` (a run's row frees no room in `remove`).
- `crates/client/render/src/gpu/draws.rs`: `Bounds` without the levels, `Bundle::look` (was `outgrown`),
  `Bundle::slack`, `shift`, `LOOK`; `census` leaves out a bundle of an older batch list. `cull.rs` is untouched
  (`View::lod` is the cull's own).
- `crates/client/render/src/lot.rs`: `Lot::side_runs`, `Lot::side_swap`.
- `crates/client/render/src/street.rs`: `cut` (was `split`), `Cut`, `name_flags`, `add_parts` (the parts with their
  flags, a group's by square too), `Street::join`, `Stats::joined`.
- `crates/client/app/src/main_loop/lot_view.rs`: one call (`s.join(lot)` after `s.frame`) and `joined` in the
  title's `street` block. Not this package's file: the smallest change that runs it each frame.
- `tools/bench/render.mjs`: `--scenarios town-day` (one line); `tools/bench/README.md`: its sentence.

## Checks

On final (the merge b4fbef6ed, the code of 9542ad9ce), in Chrome's WebGPU, with no WebGPU validation message,
page error or panic in any run:

- `tools/bench/rs-fit.mjs` (a `cargo client-loader --dev --bench` build): **46 of 46 in the worker and 46 of 46 on
  the main thread** (`fit-worker.log`, `fit-main.log`).
- The 26 picture pairs, `census.mjs` on both builds, `steps.mjs` (2 runs a pose, one hash each), three throughput
  rounds and four vsync orbit rounds, all as above.
- On the M1 (`m1-run.sh`): `cargo test -p client-render` 242 passed (8 ignored: the timing ones), and its other test
  targets passed; `cargo test -p client` passed. `cargo clippy -p client-render -p client --all-targets -D warnings`
  and the same `--target wasm32-unknown-unknown` are clean. The wasm32 release build is `m1-wasm.sh … cargo
  client-loader --bench`.
- `client.wasm` 21,384,819 bytes raw and 7,285,578 gzip -9, against base's 21,379,630 and 7,280,835: +5 KB raw,
  +4.7 KB gzip, under the 30 MB raw and 10 MB gzip budgets.

## Open points

1. **250 batches at 783 m: not met** (910 draws a frame, 888 in the main view); section 3 has the three parts and what each needs. The first (the
   land's tiles, the lot's own things from the full town view) is the largest and not the street's.
2. **The models' copies in the town's region from the full town view on** (about 250 commands at 783 m): the copies
   moved between their group's region and one for the town when every group is far, in one frame (a `Draws` call
   that moves many instances at once: `unplace` is a pass over the region's members an instance). Worked out, not
   built: the town view's frame is not faster for the 1,900 commands already gone.
3. **A flip makes its group's batches again** (a batch all hidden when made is in no bundle): the region's rows and
   its bundles of the views drawn, as a group comes all into view or leaves it. Not timed apart (the orbit's and
   the wide view's CPU in section 4 have it in them). A group is whole or not as one: a mesh of it whose own
   squares are all in view while another's are not stays by square (a `Cut` a mesh would join it).
4. **The commands that draw nothing from the play camera** are now mostly batches whose box is in the view while no
   instance of theirs is (the mirrors' above all: 297 of 402). A test an instance on the CPU for the small views
   would take them; not tried.
5. Not checked: Firefox, Safari; Low (the same code path, `streetLod` 1); a streamed big world's roam
   (`rs-roam.mjs`): a group put up while all in view goes up whole, tested natively only
   (`a_group_all_in_view_is_drawn_whole`, `a_cut_mesh_is_whole_while_all_its_squares_are_in_view`).

## How to check again

```sh
cargo test -p client-render --lib -- street gpu::          # incl. the cut, the join, the looks
cargo client-loader --bench      # web/: vite --port P; web/.assets/out served with CORS on port Q
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets medium,high --scenarios wide --scene village --throughput --warmup 12 --extra 'thread=main&radius=783&opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets medium,high --scenarios orbit-day,town-day --scene village --throughput --warmup 12 --extra 'thread=main&opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --shots <dir> --scene village --poses town-centre-783-day,town-centre-400-day,orbit-day-0,town-day --presets medium,high --headless --diags nosims --extra 'look=soft&opt=http://localhost:Q/'
bun tools/bench/steps.mjs --client rs --url http://localhost:P --state village --poses home:24,centre:60 --runs 2 --census
```
