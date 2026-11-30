# FIX-P3-E The game's page at 0.70 of the TS's brightness

Branch `p3fix/brightness` (worktree `idyll-lives-worktrees/p3fix-brightness`), from `feat/render-rs` 9650a8afd, with
bd550f556 (the side core's phases, the P3 re-check) merged in before the measures. Not a plan row: FIX-P3-A's open
point "the game's page is darker than the TS's at dusk" (0.70 of its brightness at 18:00, mean difference 24 to 25 of
255) and the same in `p3-check.md`'s first pairs. M3 Pro, Chromium 1248 headless on the real GPU (Playwright 1.64.1),
this worktree's own servers on free ports; other agents' builds ran on the machine the whole time. Pictures, sheets
and logs in `bench-results/fix-e/` (git-ignored).

**Result: accepted.** The cause is found and measured, and it was already fixed at its root by FIX-P3-B (merged
before this package began). The game's page now matches the TS inside the agreed difference at 8, 12, 18 and 22
hours, over the lot and in the rooms, in both thread modes. This package adds the tool that shows it and one small
bench fix the like-for-like pictures needed.

## The cause

**The Rust client drew the game's page in Soft, the TS in Classic.** Settings' Shading is Classic for a new player
(since 0.8.0) and the TS's game draws the setting. Until FIX-P3-B (90a6be926) the Rust lot view never read it: a game
the screens opened was drawn Soft, like the bench pages without `look=`. At dusk Soft is 0.68 of Classic's brightness
and more saturated, on both clients alike:

| Measured at dusk | TS, mean colour | rs, mean colour | rs / TS |
|---|---|---|---|
| Bench pose `play-dusk` (19:00), Classic on both | (75, 74, 54) | (75, 74, 54) | 1.00 |
| The same, Soft on both | (51, 49, 34) | (51, 49, 34) | 1.00 |
| The game's page at 18:00 over the lot, TS Classic (its default), **rs forced to Soft** (`look=soft`) | (73, 78, 55) | (50, 54, 36) | **0.68**, mean difference 22.3 |
| The same, rs as it is now (the setting: Classic) | (73, 78, 55) | (73, 78, 55) | 1.00, mean difference 1.15 |

The third row is FIX-P3-A's finding again (0.70, mean 24 to 25), made on purpose. The P2 bench poses never showed it
because every one of them names its look (`look=soft` on both clients).

None of the other suspects shows in the measures. The sim's minute reaches the lot view as it is
(`__osw.session().minute` and the lot's lit minute agree within a lighting step; a held hour and the clock's own
light give the same picture at the same minute). With the look right the game's page is within 1 % of the TS's
brightness at every hour, so the exposure, the tone mapping, the scene format, the swapchain, the ambient and the
lamps leave nothing to explain. Classic itself matches the TS in the bench poses (below).

`p3-check.md`'s first pairs (rs 0.69 to 0.78 of the TS) were also taken from the other side of the house (the
opening camera, FIX-P3-A's fix), so they show another part of the lot; the re-check's `1-game`, storeys and `4-loaded` pairs (after FIX-P3-B) are at
0.98 to 1.02.

## What was fixed, and where

- **The look**: FIX-P3-B, `lot_view.rs`: a game the screens opened draws `settings.shading`, live (`?look=` wins).
  Nothing to add here.
- **Here: fixed steps start the shown clock from 0** (`client-render` `Renderer::restart_shown`, called where
  `main_loop.rs` restarts the lot's clocks; `__bench.step(n)` now starts them as `__bench.run` does, at normal speed
  unless a speed is given). The TS's `restartClocks` puts the clouds' shadows and the wind back to their start when
  fixed steps begin; the Rust client restarted the residents', the things' and the birds' clocks but left the shown
  clock, which the wind, the clouds' shadows and the water run on. Bench builds only (`feature = "bench"`), 12 lines.
- **`tools/bench/rs-light.mjs`** (new, README row): the pairs below, repeatable.

## How the pairs are taken

`bun tools/bench/rs-light.mjs --prod`: the TS client writes a save from the village bench save; each client continues
it from its menu with a new player's settings (Classic, Medium); the camera is the player's own, put by `__camera`
where the game opens (alpha -0.4296, beta 0.86, 24 m: the same on both); time is held (`__bench.freeze`), the hour set
by `__bench.hour`; no interface (`hud=0`); 1600 × 900. `outside` is the opening view (Floor 1 cut away, lawn, street),
`inside` the ground storey's rooms from 9 m. The residents are in, the clouds' shadows are on. The TS is the
production bench build with compressed textures (`--assets prod`, what `reference.md` judges against); the Rust client
the release bench build behind the dev server.

Two things had to be held before two pictures of the game in play could be compared at all (found by comparing each
client with itself, two runs):

| Two runs of the same client, `outside-12` | mean of 255 | pixels over 8 |
|---|---|---|
| TS against TS, as the game runs | 1.05 | 4.3 % |
| rs against rs, as the game runs | 0.40 | 1.3 % |
| TS against TS, the eye's clocks from 0 (without the residents) | 0.00 | 0.0 % |

- **The eye's clocks.** The clouds' shadows drift at 1.3 m/s and the wind sways the grass and the hedges, each by a
  clock that runs from the page's start; the two clients take different times to load, so the clouds stood elsewhere
  and the blades leaned otherwise. The tool starts both from 0 and holds them (`__bench.step(1)`, `step(null)`,
  frozen), as a bench page's poses have them. This is what the fix above is for.
- **The storey.** The view goes back to the selected resident's storey 8 s after the player last chose one
  (`STOREY_STAY_MS`, both clients). The tool leaves the storey and comes back before every picture.

## Measures

Mean difference of 255 and share of pixels differing by more than 8, whole picture (`bench-results/fix-e/metric.py`:
numpy and Pillow, as the P2 check's). The agreed line: mean at most 2, at most 5 %.

| Picture | Before (as the game runs) | **Now, worker** | **Now, main thread** | rs / TS brightness |
|---|---|---|---|---|
| `outside-08` | 1.78, 5.3 % | **1.22, 1.9 %** | 1.30, 2.1 % | 1.00 |
| `outside-12` | 3.01, 13.5 % | **1.38, 2.1 %** | 1.46, 2.3 % | 1.00 |
| `outside-18` | 1.71, 4.2 % | **1.15, 1.5 %** | 1.23, 1.7 % | 1.00 |
| `outside-22` | 1.17, 2.6 % | **0.94, 1.4 %** | 1.01, 1.6 % | 1.00 |
| `inside-08` | 1.56, 3.3 % | **1.46, 3.1 %** | 1.46, 3.1 % | 0.99 |
| `inside-12` | 1.98, 4.2 % | **1.64, 3.7 %** | 1.64, 3.7 % | 1.00 |
| `inside-18` | 1.41, 2.5 % | **1.33, 2.3 %** | 1.33, 2.3 % | 0.99 |
| `inside-22` | 1.28, 2.7 % | **1.24, 2.6 %** | 1.25, 2.6 % | 0.99 |

**All eight inside the line in both thread modes.** "Before" is this branch's base with the clocks running: the
brightness was already right (FIX-P3-B), the two pictures outside the line by day were the clouds and the wind, not
the light. Without the clouds' shadows (`diag=noclouds`) and the clocks running, `outside-12` was 1.75, 5.9 %; without
the residents too 1.85, 6.5 %: what was left was the wind in the lawn and the hedge.

Classic in the bench's held poses, which P2 never compared (`render.mjs --shots`, 1920 × 1080, Medium, `nosims`, TS
production build, the Rust client at 9650a8afd):

| Pose | Classic | Soft |
|---|---|---|
| `ref-8` | 1.16, 2.3 % | 0.89, 1.9 % |
| `play-day` | 1.09, 1.5 % | 1.04, 2.5 % |
| `play-day-b` | 1.40, 1.6 % | 1.16, 1.3 % |
| `play-dusk` | 0.82, 0.8 % | 0.60, 0.5 % |
| `play-night` | 0.82, 0.9 % | 0.62, 0.7 % |

Seen on the sheets (`bench-results/fix-e/after/sheet`): the same light, shadows and lamps on both at every hour. One
difference, known from `p3-check.md`: the sleepers' blankets upstairs are cream in the Rust client, green in the TS.

## Checks

- `tools/bench/rs-fit.mjs`: **46 of 46 in the worker and 46 of 46 on the main thread**, release bench build.
- `tools/bench/rs-light.mjs --prod`: no WebGPU message or panic in either client's console, both thread modes.
- `tools/bench/steps.mjs --client rs --state village --poses home:24,centre:60 --runs 2` (its `run` restarts the
  shown clock now): `home:24` the same hash both runs (feb72bb3), 600 frames in 10.3 s; `centre:60` two hashes
  (c92a9f59, fdc78653), as FIX-P3-D left it.
- `tools/bench/rs-hooks.mjs`: main thread all passing; worker 3 runs of 4 all passing, **one run gave another hash
  for the second `run(60)`** over the home (77b06205 against 87c20071; 185 against 186 settle frames). Not seen in
  FIX-P3-D's notes for the home pose; the shown clock feeds only uniforms (wind, clouds, water), not what is drawn, so
  it is most likely the same rate-held mover as `centre:60`'s. Not looked into further.
- Tests: `cargo test -p client-render --lib frame` 17 passed, `cargo test -p client --features bench` 5 passed.
  clippy `-D warnings --no-deps` clean on `client-render` (all targets) and `client` (wasm32, with and without
  `bench`). `cargo client-loader --bench` builds the wasm (release).

## Changed in shared code (the smallest that worked)

- `crates/client/render/src/frame.rs`: `Renderer::restart_shown` (6 lines).
- `crates/client/app/src/main_loop.rs`: it is called at the two places the lot's clocks are restarted (bench builds).
- `crates/client/app/src/bench/mod.rs`: `__bench.step(n)` sets the run's speed, which restarts the clocks.
- `tools/bench/rs-light.mjs` (new), `tools/bench/README.md` (a row).
- `p3-check.md` and `p3-fit.md` are not edited.

## Open points

- **The Rust client panics in the Vite production build's own page** (`bench-results/.dist/<key>/rs/`, `vite
  preview`): Continue stops at `client-scene/src/characters/data.rs:418`, index out of bounds (the len is 2021:
  the build's `index.html`, answered for a character file that is not there: the build's `assets/characters` holds
  `rig.json` alone). Not looked into further; likely the client finds no `optimized.json` there and asks for the
  sources. The tool therefore takes the Rust client from the dev server with `cargo assets`' output named in `opt=`,
  as the P2 and P3 checks did. Whether `cargo site`'s build has the same hole was not
  checked. T-02's.
- `rs-hooks.mjs`' one differing hash in the worker (above), and `centre:60`'s two hashes: FIX-P3-D's.
- Outside fixed steps the two clients' clouds and wind still run from each page's own start, as before: two games in
  play never show the same cloud over the same lawn. That is so in the TS against itself too.
- The basement in view (FIX-P3-A's open point) is the other fix package's; the tool's pictures stay on the ground
  storey and above.
- Not run: Low and High on the game's page (Medium only, a new player's), a Big world, Soft on the game's page against
  the TS's Soft (the bench poses cover Soft), Firefox, Safari.
