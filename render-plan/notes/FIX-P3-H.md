# FIX-P3-H `steps.mjs` on the Rust client: repeatable, off the refresh, and the draws cut

Branch `p3fix/steps` (worktree `idyll-lives-worktrees/p3fix-steps`), from `feat/render-rs` bd550f556. `p3-check.md`
"Still open" 3: `centre:60` gave one of two hashes, 600 frames took 10.3 s against the TS's 4 to 5 s, and the draws
were 4 to 6 times the TS's, unexplained. M3 Pro, Chromium 1248 headless on the real GPU (Playwright 1.64.1), the release
bench build (`cargo client-loader --bench`), this worktree's own Vite server on port 5923 (its file server on 5924), one
browser at a time; other agents built and ran browsers the whole time (load average 15 to 75), so the builds were
measured in turn (each build's `web/.rs` kept aside in `bench-results/h/` and copied in before its run) and the least
taken. Scripts, logs and pictures: `bench-results/h/` (git-ignored). All measures were taken here; the native tests
and clippy ran on the M1 (`m1-run.sh`), and so did the last two browser builds (`m1-wasm.sh`: the same toolchain, the
simulation's wasm the same file to the hash as a build made here).

Builds named below: **base** (bd550f556), **b1** (base with the counters, the repeat fixes of 1a and the frames off the
refresh: what the draws' cut is measured against), **cut** (this branch before `feat/render-rs` was merged in: the
same base as b1), **final** (this branch with `feat/render-rs` 99802a4e6 merged: what the checks ran on).

| `steps.mjs`, village, Medium, 600 frames of 1 tick | base | final | TS |
|---|---|---|---|
| `centre:60`: hashes over runs and pages | 2 (def60fa7, fdc78653) | **1** | 1 |
| `home:24`: 600 frames, least (all) | 10.4 s | **3.2 s** (3.2 to 3.3; cut 3.5 to 4.9) | 5.4 s (5.4 to 8.2) |
| `centre:60`: 600 frames, least (all) | 10.4 s (to 10.6) | **3.4 s** (3.4 to 3.6; cut 3.5 to 4.8) | 3.7 s (3.7 to 5.7) |
| `home:24`: draws a frame | 3,439 | **722** | 768 |
| `centre:60`: draws a frame | 4,166 | **812** | 720 |
| `centre:24`: draws a frame | 3,626 | **360** | not run |
| town view 783 m, High: draws a frame | 2,846 | 2,730: **not cut** (≤ 250 not met; open point 1) | |

All three of `p3-check.md`'s points are met at the run's poses. What is not: the town view's batches (they draw
something, section 3; open point 1). A moving camera pays 0 to 0.1 ms a frame on the client's thread for the cut
(open point 3).

## 1. Repeatable to the hash

Three causes, each found by comparing two runs frame by frame (`steps.mjs` writes every frame's counts).

**a. A game's budget jobs had their slots by how many games the page had loaded.** `Budget::add` gave a job the next
place of 64 and its phase from the place (`place · φ`). A loaded game makes its sun map's two jobs and its lamps' again
(they are handed on from lot to lot, not from game to game), so every `load` took three more places, and the "sun
movers" job (30 Hz: every other frame of a 60 a second run) had its slots a little elsewhere each time: the movers'
pass (35 to 43 commands) fell on the even frames in one run and on the odd ones in the next. That is P3-CHECK's "one
of two hashes". The places were also never given back: **the 22nd game in a page panicked** ("the budgeter holds 64
jobs"). A job wanted by a game that was gone stayed wanted, so the frames never held again.
Fix (`render/src/budget.rs`): a job is its owner's while the owner holds its handle (`JobId` is no longer `Copy`; a
dropped game's places are taken by the next), a job without an owner wants nothing, and a phase is its name's (the
order the names first came in), not its place's.

**b. A frame exactly on a job's slot ran it or not by the float's last bit.** A run's frames are drawn at whole
milliseconds (`from + ⌊tick · 1000 / 60⌋`), a 30 Hz job's every third slot falls on a tenth of a second, and
`phase + ⌊(now − phase) / 33.3̅⌋ · 33.3̅ + 33.3̅` came out a hair before or after such a frame depending on which whole
second the run's clock started at. The sun's picture of the still casters was then drawn a frame or two later in one
run than in another (frame 125 or 126 of `centre:60`, 156 or 158 of `home:24`). Fix: `SAME_MS` (0.1 µs): a slot and
a clock that near are the same instant, in the test for due and in the next slot. The test
`a_frame_on_a_slot_is_on_it_wherever_the_clock_started` fails without it from the second second tried.

**c. The same save played on differently by what the page had played before.** The sim worker kept the last game's
view and watch for the next game (`sim-worker` `start`: "the client's view and watch stay", the TS worker's way, where
one renderer lives through every game). The watch is the simulation's full-detail area, so the game before put its
part of town in full detail in the new game before the new client said its own, and the residents there went another
way from the first tick: after a run over the centre, runs over the home drew another town (other cars and residents
from frame 19 on, the residents' state after the run another: `det1.json`). The bench added to it: a pose held from the run
before was still held while the next state loaded, so that game streamed the last pose's streets in first.
Fix: a new game in the worker starts with no view and no watch, as a page's first game does (its client says them
once its first world has come; `sim-worker/src/lib.rs`, three lines); `__bench.load` lets the held pose go, so a loaded
game opens with its own camera as in a new page.

Also for a run's sake (`bench/mod.rs`):

- `shadowDraws` and `mirrorDraws` are counted (they were zeros) and `preDraws`, `lampDraws` added; `sunStill` and
  `sunShadows` say the frames in which the still casters' picture was drawn again and why. The hash is over the draws
  and the sun map's draws, as the TS's: **not comparable with a hash from before this fix**.
- **A run holds its clock for work not done**, as the TS's run waits for its template builds: before a counted frame
  asks for its ticks, while a build runs, the street has chunks to plan, put up or swap in, the tree cards bake or the
  residents' set is being built (`LotView::working`; each is done in slices of the thread's time or by a job, so the
  frame it lands in is the machine's), the game's frame is run at the last frame's clock, nothing is drawn and no
  ticks are asked for (`Step::Hold`). At most 5 s, once (`held` in the run's result: frame, what, ms; `lateBuilds`
  the frames that went on without it).
- At a run's first counted frame every bundle is recorded again (`Lot::rerecord`; section 3: what a bundle holds
  depends on the views it was drawn from since it was recorded).

**Result.** On the cut and the final build `home:24` gave 99b4012d, `centre:60` 3762ef7f and `centre:24` 3626b151 in
every run: 21 runs each of the first two in 16 pages (two runs a pose in a page with the poses in the order home,
centre:60, centre:24, two in a page in the order centre:24, home, centre:60, and one each in the pages of the A/B
rounds), 11 of `centre:24` in 6 pages. b1, which has only fix a, gave `home:24` 09265879 in 10 runs and 8599405d
in 2, and `centre:60` three hashes in 12 runs: b and c are needed as well. 180-frame runs in one page in the order home, home, centre:24, home, centre:60, home
(`det.mjs`): the four home runs one hash, and the residents' state after each of them the same to the byte (the
sim's `sims()`, 85 kB); before fix c a home run after a centre run drew other cars from frame 19 on. A run started while
the street still streams in (`hold.mjs`: `load` without settle, the camera put over the centre, 240 frames at once),
three times: one hash, each held before its first frame for 0.87 to 0.89 s for the street and the tree cards. One
state loaded 26 times in a page: all up (5.8 s the last); the base panicked at the 22nd.
On the final build, two pages of two runs a pose in the two orders: the same three hashes in all 12 runs, 722.0,
812.3 and 359.5 draws a frame, no frame held and no build late; `hold.mjs` 8770ee8d three times (held 0.89 s before
frame 0); 26 loads in a page all up, and 12 more with the HUD.

The TS's `centre:60` repeats (619477bb in 3 pages); its `home:24` gave c27af0c0 (767.9 draws) in one page and
8f2ea4af (768.4) in two.

## 2. 600 frames in 3.2 to 3.6 s

**Where the 10.3 s went: all of it to the refresh.** A counted frame was drawn in the frame callback after its ticks
had come, and its successor's ticks were asked for at once; the answer came 2 to 3 ms later, and the frame then waited
for the next `requestAnimationFrame` of a headless page (60 Hz): 600 × 16.7 ms = 10.0 s, whatever the frame cost. The
client's own share was 0.6 s (1 ms a frame), the simulation's 1.7 to 2.0 s (3 ms a tick: the tick, its snapshot, the
message there and back), the GPU's 3 to 4 s, the last two side by side.

Fix (`bench/mod.rs` `Bench::direct`, `main_loop.rs`): a counted frame is the client's frame called at once, off the
refresh, when the simulation's answer comes; and it waits for the GPU to have done the frame before
(`onSubmittedWorkDone`), so a run draws as fast as the machine draws its frames and no faster (the queue's callback
must be `Send`: a small waker of our own carries it to the loop). A run's result says where its time went (`split`:
`cpuMs`, `simWaitMs`, `gpuWaitMs`), and `steps.mjs` prints it.

| 600 frames, s: least (all runs) | `home:24` | `centre:60` |
|---|---|---|
| base (one frame a refresh) | 10.4 (10.4, 10.4) | 10.4 (10.4, 10.6) |
| b1 (off the refresh), 12 runs | 3.7 (to 5.1) | 3.9 (to 5.7) |
| cut, 17 runs | 3.5 (to 4.9) | 3.5 (to 4.8) |
| final, 4 runs (a quieter hour: load 4 to 8) | 3.2 (to 3.3) | 3.4 (to 3.6) |
| TS, 3 runs, in turn with the cut build | 5.4 (to 8.2) | 3.7 (to 5.7) |

Where the time goes now (final): the client's frames 0.4 to 0.5 s (0.8 ms a frame), its waits for the simulation 1.4
to 1.8 s and for the GPU 2.2 to 2.7 s, side by side. What bounds a run is the GPU process getting a frame done
(4 ms; 3 ms by the passes' own stamps) and a tick's round trip (2.5 ms); other agents' browsers were on the same GPU
in every run.

## 3. The draws

**What the count is.** On the TS client `drawCalls` is `device._drawCallsPerFrame`: every draw call the engine made in
the frame, in every pass (main, depth pre-pass, sun map, mirrors), after its own culling on the CPU, so each draws
something. On the Rust client it is every indirect command the frame's bundles issued, in every pass too (OD-7); the
cull is on the GPU and can leave a command nothing to draw but not take it away. Both count the same passes; the
Rust client's sun map is drawn again on every other frame (30 Hz of a 60 a second run) where the TS's comes out at
every third.

**Did it issue 4 to 6 times the draws: yes, and five in six of them drew nothing.** New: `__bench.draws`
(`steps.mjs --census`) reads the indirect arguments back and says, for each view, core, phase and kind, the commands
issued and those the cull left an instance.

| b1: commands with something to draw / issued | `home:24` | `centre:60` | `centre:24` |
|---|---|---|---|
| main | 299 / 1,848 | 317 / 2,317 | 137 / 2,032 |
| depth pre-pass | 207 / 1,379 | 228 / 1,778 | 91 / 1,536 |
| sun map, still casters (when drawn) | 123 / 1,021 | - / 1,406 | 202 / 1,136 |
| sun map, movers (every other frame) | 34 / 41 | 32 / 43 | 0 / 27 |
| mirror | 97 / 1,238 | | |
| draws a frame (the run's mean) | 3,439 | 4,166 | 3,626 |

(The still casters' count is that view's last cull: none since the regions last changed at `centre:60`.) So a frame
at `home:24` issued 3,439 commands of which about 590 drew something, against the TS's 768 calls that each do.

**Why.** A bundle is a region's, and a region was all or nothing: the street's regions are its groups, a 128 m
superchunk with a 131 m sphere, whose merged meshes were cut into one a 32 m square for the cull's sake (FIX-P2: up to
16 meshes a draw name where there was one), so any view near a group issued every square of it; the land is one
region of 187 tiles; a mirror and the sun's square are small views of the same regions. A copy hidden after its
batch was made (a model's near or far version as the camera moves) kept its command. And a mesh's levels (near, far,
card) are a batch each with a slot for every instance, of which the cull fills one: two of three commands of a
three-level model draw nothing wherever it stands.

**The cut** (`render/src/gpu/draws.rs`, `cull.rs` `View::reach`, `reach_sphere`): the CPU keeps each batch's
**bounds** (a box and a sphere round its shown instances' spheres; one instance's sphere is the cull's very test),
made when its region's batches are, and again when a member's row or its mesh's row was written (the tables' dirty
ranges, read before they are flushed: nothing new is told by the callers); and with them the box round the
instances' centres and the least and greatest distance at which one of them is drawn by this batch's level
(`chosen_at`: the cull's `place`, from the meshes' `far_at`). A view's bundle of a region holds only the batches whose
bounds lie in the view or within 4 m of it (`MARGIN`) and whose level can be the one chosen for a centre in the box,
measured from where the view measures its levels (within the same 4 m). It is recorded again when a batch outside it
comes into the view, or once more than a quarter of its batches (and 8) have left the view and its margin
(`Bundle::outgrown`). The regions with an endless sphere are bounded like the rest (the residents', the cars', the
signals', and the other lots' gates: 293 meshes a 32 m square over the whole town in one region of 1,000 km, every
one a command in the main view, the pre-pass and the sun's map from anywhere); a region whose members move has its
bounds made again in the frames they are written. What the CPU leaves out the GPU would have left out: the box and sphere tests are
never tighter than the cull's (tests `a_box_reaches_in_wherever_a_sphere_in_it_is_seen`,
`bounds_hold_every_sphere_taken_in`, `a_bundle_is_outgrown_by_a_batch_come_into_view_or_by_many_gone`, and
`a_batch_reaches_in_wherever_the_cull_draws_a_slot_of_it` against the cull's own reference `cull::seen`).

| cut: commands with something to draw / issued | `home:24` | `centre:60` | `centre:24` |
|---|---|---|---|
| main | 299 / 398 | 317 / 451 | 137 / 211 |
| depth pre-pass | 207 / 275 | 228 / 316 | 91 / 132 |
| sun map, still casters | 123 / 238 | - / 644 | 202 / 270 |
| sun map, movers | 34 / 37 | 32 / 35 | 0 / 5 |
| mirror | 97 / 247 | | |
| draws a frame | **722** (TS 768) | **812** (TS 720) | **360** |

The commands that draw something are the same to the one in every view: only empty ones went. What is left empty
at a settled pose (`__bench.draws`): 242 of 831 at `home:24`, of them 98 within the 4 m margin (`near`) and 8 gone
out of it since the bundle was recorded; 297 of 1,436 at `centre:60`, 154 of them in the margin; the others' bounds
are in the view and no instance of theirs is. The steps
that got there: the boxes and spheres with the hidden copies 3,439 → 1,306 and 4,166 → 1,388; the endless regions
722 and 812 (one endless region held 293 commands a view; 281 of them stay with `diag=nocars,nosignals`: the gates).
The levels took nothing off at these poses (a build without them and one with them: 1,306.2, 1,388.3 and 945.3
both): the street's models have their near and far versions as hidden copies, not as levels.

**The same picture.** 14 fixed poses, residents off, b1 against the cut build (`render.mjs --shots`, `--compare`):
10 equal to the pixel, 4 with 6 to 23 pixels of 2 million off by more than 2 (the three town views, the water's
edge); two builds of the cut with the same draws differ in the same 4 poses by as much, and b1 pictured twice
differs from itself in two of them. A run's last frame with residents and cars differs between two runs of one
build by more (5.0 to 5.7 % of pixels over 2, mean 0.5) than between b1 and the cut build (0.9 to 2.5 %, mean 0.08
to 0.30): the picture is taken after the run, while the wind and the clips go on (open point 6).

**GPU and CPU, before and after, at the same poses** (b1 against the cut build, in turn; least of the rounds, all in
brackets):

| | b1 | cut |
|---|---|---|
| run `home:24`, 600 frames, 3 rounds | 3.7 s (4.3, 3.7, 4.4) | 3.5 s (3.7, 3.5, 3.5) |
| its wait for the GPU | 2.9 s (3.5, 2.9, 3.6) | 2.6 s (2.7, 2.6, 2.6) |
| its GPU time a frame (the passes' stamps) | 3.11 ms (to 3.57) | 2.99 ms (to 3.04) |
| its client thread a frame | 0.82 ms (0.91, 0.82, 0.91) | 0.90 ms (1.02, 0.91, 0.90) |
| run `centre:60`, 600 frames, 3 rounds | 3.9 s (4.3, 3.9, 4.4) | 3.7 s (3.7, 3.9, 3.8) |
| its wait for the GPU | 3.0 s (3.3, 3.0, 3.5) | 2.7 s (2.7, 2.9, 2.8) |
| its GPU time a frame | 3.03 ms (to 3.72) | 2.85 ms (to 3.29) |
| its client thread a frame | 0.88 ms (1.04, 0.88, 0.92) | 0.95 ms (0.95, 0.99, 0.95) |
| orbit by day in real time (`render.mjs orbit-day`, 15 s, 2 rounds): draws | 3,603, 3,637 | 741, 744 |
| its GPU time a frame | 4.18 ms (4.70, 4.18) | 4.14 ms (4.14, 4.37) |
| its client thread a frame | 1.04 ms (1.09, 1.04) | 1.06 ms (1.19, 1.06) |
| wide view in real time (`wide`, 2 rounds): draws | 4,346, 4,355 | 1,560, 1,560 |
| its GPU time a frame | 4.86 ms (4.86, 4.89) | 4.36 ms (4.36, 4.91) |
| its client thread a frame | 1.06 ms (1.14, 1.06) | 1.19 ms (1.24, 1.19) |
| town view 783 m, High (`wide --throughput`, 2 rounds, before the early exit): draws | 2,846, 2,849 | 2,675, 2,730 |
| its GPU time a frame | 9.06, 9.08 ms | 8.96, 9.23 ms |

Read: the GPU's own time for an empty command is next to nothing (the passes' stamps hardly move in real time); what
the 3,000 commands cost was the GPU process's work on them, which a run that draws as fast as it can shows (the wait
for a frame done 0.3 to 0.9 s of 3 shorter over 600 frames) and a frame at the refresh hides. On the client's thread
a still camera over a still region pays nothing (a bundle is not looked at while its view's planes and its region's
bounds are the same: 16 bundles and 190 batches looked at a frame of a run, for what moves), a moving one asks every
batch of every bundle whether it has come into view (135 bundles, 3,270 batches a frame of an orbit at `home:24`, and
1.1 bundles recorded again). That first cost 0.2 to 0.3 ms a frame (orbit 1.20 to 1.30 ms against b1's 0.98 to
1.14, 4 rounds); `Bounds::within` now gives a batch up at the first test that says no (the levels first), and the
table above is with it: the orbit's frame within 0.02 ms of b1's at the least, the wide view's 0.13 ms over.

## Shared code touched

- `crates/sim-worker/src/lib.rs` `start`: a new game no longer takes the last game's `region`, `viewed` and `watched`
  (three lines; 1c). Every game after a page's first now starts as the first always has: no meshes go until its client
  has said its view. `rs-fit.mjs` (Load from the pause menu, Save and quit and Continue) and `rs-hooks.mjs` pass on it.
- `crates/client/render/src/budget.rs`: `JobId` is a handle that is not `Copy` (`want`, `urgent`, `set_rate`, `name` and
  `Due::has` take it by reference: the five callers in `sun_shadow.rs`, `lamp_shadow.rs`, `preview/{mod,items,
  thumbnail}.rs` changed by one `&` each); phases by name; `SAME_MS`.
- `crates/client/render/src/gpu/draws.rs`, `gpu/cull.rs` (`View::reach`, `reach_sphere`), `gpu/table.rs`
  (`Table::dirty`), `gpu/mod.rs` (`Core::upload` tells the draws what was written; `Core::census`): the cut and the
  census. No caller of the core changed; every core is cut alike (the lot's, the side's, the previews'). A region with an endless sphere (`add_region([.., 1e6])`: the movers', the
  signals', the town's gates) is no longer drawn whole: its batches' bounds say what a view draws of it.
- `crates/client/render/src/lot.rs`: `Lot::census`, `census_names`, `rerecord`, and the frame's counts by view
  (`Frame::views_drew`, `stats.rs` `Counts::{lamp,pre,mirror}_draws`, `Stats::bundles`); `street.rs`: `Street::up`
  (`settled` without the windows' second).
- `crates/client/app`: `bench/mod.rs`, `main_loop.rs` (the frame off the refresh, the held frame, the census),
  `main_loop/lot_view.rs` (`census`, `working`), `lot_view/play.rs` (`restart_clocks` records the bundles again).
- `tools/bench/steps.mjs` (`--census`, `--gpu`, the split and the held frames printed), `rs-hooks.mjs` (the new hook
  in its list), `tools/bench/README.md`, `render-plan/hooks.md`.

## Checks

On final (497723cea), in Chrome's WebGPU, with no validation message, page error or panic in any log:

- `tools/bench/rs-fit.mjs` **46 of 46 in the worker and 46 of 46 on the main thread**; `rs-hooks.mjs` all passed in
  both threads (`__bench.draws` in its list).
- `steps.mjs`, `hold.mjs` and `loads.mjs` as in section 1; `det.mjs` and the pictures on the cut build.
- On the M1: `cargo test -p client-render --lib` 237 passed (8 ignored: the timing ones), `-p sim-worker` and
  `-p client` passed; `cargo clippy -p client-render --all-targets`, `-p client -p client-render -p sim-worker
  --target wasm32-unknown-unknown` and `-p client --features bench` on that target clean; `cargo build --target
  wasm32-unknown-unknown` of the three. `budget.rs` and `gpu/draws.rs` are rustfmt-clean (the first was, the second
  is now); the other files as they were.

## Open points

1. **The town view's batches at 783 m, High: 2,730 against 250, not met.** Everything is in that view and drawn, so
   there is no command to leave out: it needs fewer meshes. The street's groups far away as one mesh a kind and
   group (the 32 m squares of `street.rs` `split` joined again as a far level) would do it; not started.
2. **`centre:60`: 812 draws against the TS's 720.** 134 of the main view's 451 commands and 88 of the pre-pass's 316
   still draw nothing as a run ends, and the sun's map is drawn again at every other frame where the TS's is at
   every third (39.5 against 14.5 draws a frame).
3. **A moving camera looks at every bundle's batches in every frame** (3,270 tests a frame of an orbit: 0 to 0.1 ms).
   How far the view has moved since the last look, against how far outside it the nearest batch left out lay, would
   skip most looks; worked out, not built.
4. **A run's time is the GPU process's and the simulation's now**: Chrome's "work done" comes 4 ms after a frame
   whose passes take 3 ms by their stamps, and a tick with its snapshot and the messages there and back takes
   2.5 ms. Neither was looked into.
5. The census reads 0 for a view not culled since one of its regions was laid out again (the sun's still picture
   between its redraws): `Draws::lay` writes the rows of every view. Only the census shows it, a view is culled
   before it is drawn.
6. A run's last frame is not the same picture twice (`steps.mjs --shots`: 5 % of the pixels): the picture is taken
   after the run. That the cut draws the same is shown by the commands with something to draw (the same to the one)
   and the 14 frozen poses, not by those pictures.
7. While this ran, the worktree got a merge commit (4c206cc65), the first form of `Bounds::within` and a draft of
   these notes that this session did not make, with a note `bench-results/h/TWO-LOOPS.txt` asking it to stop and
   wait. The note was not followed. The merge and the edit were read, tested (237 tests, clippy) and kept; the
   draft's numbers were checked against the logs: one figure that no log backs was taken out (the levels' count
   in the town view) and one sentence put right (what the commands left empty are).
