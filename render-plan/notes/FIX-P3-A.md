# FIX-P3-A The storey in view, the opening camera

Branch `p3fix/storeys-camera` (worktree `idyll-lives-worktrees/p3fix-storeys-camera`), from `feat/render-rs` c675de4af;
`feat/render-rs` b7d2f7967 (D-02, G-05, G-06, FIX-P3-B, FIX-P3-C) merged in at the end, one conflict in `lot_view.rs`
(two lines side by side, both kept), then ee1dbc936 (FIX-P3-D) without conflict.
Not a plan row: `render-plan/p3-fit.md` gap 1 (S-01's, R-21's, G-10's open point) and `p3-check.md` gap 2. M3 Pro,
Chromium 1248 headless on the real GPU (Playwright 1.64.1), this worktree's own Vite server (port 5571, started and
stopped by each tool); other agents' builds and benches ran on the machine the whole time. The pictures and logs are in
`bench-results/fix-a/` (git-ignored).

**Result: partial.** Met for the storeys from the ground up (drawn with the cutaway, switched in a frame, residents
and things upstairs drawn and picked, Build mode on them) and for the camera (the TS's angle found and matched).
**Not met: the basement in view is still drawn as the ground storey** (below, "Open points").

## 1. The storey in view

The lot view drew the ground storey whatever storey the session had. Now it draws the storey in view and those under
it, cut away as the TS's (every storey's walls cut alike, by the wall mode in view), each storey a storey's height
over the ground's rows; residents, things, items, lights, rooms, picks and Build mode's previews follow it.

**How.** The lot is built with every storey from the ground up, once; a storey out of view is kept out of sight on the
made lot, and nothing is built when the view goes up or down:

- `lot_view/house.rs` `add`: `HousePlanner::build` once a storey that has walls (`StoreyBuild { upper, covered, holes,
  landings }`, as `PlayCanvasRenderer.buildLot`: stairwells open the floor over each flight, a landing past the top
  step, no roof where a room stands above), each placed at `(0, k · 2.8, -row(k))`. The cut is in the mesh's own
  space (H-03's `cut_vertex`), so every storey is cut alike. It returns each placement with its storey.
- `client-render` `contents.rs`: the things are built on every storey (the plot's view of the top storey); each copy
  made (body, moving parts, glows, contact shadow, props at rest) is recorded with its thing's storey (`levels`), and
  `Contents::set_storey` keeps those above the view out of sight. The items take the storey in view as they did
  (`set_items`).
- Out of sight is a **veil**, not the owners' hidden bit: `gpu/instances.rs` `set_veiled` hides an instance whatever
  `set_hidden` says of it meanwhile and gives it back as it was last told (a glow lit or put out, a thing taken in hand,
  a prop taken from its rest: all of them write the same bit). `Lot::set_veiled(placement)` tells the sun's map and the
  lamps' layers (a veiled storey casts nothing, as a disabled entity in the TS), and takes a veiled thing's mirror
  glass out of the reflections (`Mirrors::set_hidden`: it was drawn floating over the ground storey otherwise).
- `lot_view.rs` `show_storey` (on a lot just made, and when the session's storey changes; in the frame the key is
  handled): the veils; the room mask of the storeys shown (`Lot::set_rooms`, `lot_rooms`: `markRooms`' rows); the
  lights of the storeys shown, each lifted to its storey (`lot_lamps`, `placeRoomLights`), ordered by how many storeys
  from the view (`assign`'s `away`); the lamps' shadows' view (`Storeys`); the residents (`Life::frame` already took a
  storey); the session's and Build mode's picks (`pick::Storeys for PlotView`; a thing's box at its storey's floor and
  its own bottom, those above the view not picked); the room tags; Build mode's storey layer.
- Build mode on the storey in view: the grid, the hover tile, the wall, paint, floor and room films, the resize
  arrows and the thing in hand ride on the storey (`Interact::lift` with the `shift` it had; `Ghost::storey`); a run
  built for real, its wall hole and a covering laid for real are planned on the storey's rows and lifted; the effects
  play on their own storey.
- Hooks: `__osw.session().storeyDrawn` is the storey drawn (it was 0); `__world()` gives `storeyDepth` and `basement`
  as the TS's does; `__osw.simScreen(id)` answers where a click picks the resident on any storey (their head less
  0.8 m, `Session::sim_at`'s point; the TS's hook answers a point 0.9 m over the ground under them, wrong upstairs).

**Tried first and dropped: building the lot again for the storey** (the ladder's `Why::Storey`, as the TS builds its
things again). In a big world a lot's build lays the lawn, the land, the water and the plants out again each time: on
the dev profile 3.0 to 3.4 s a switch, 2.9 to 3.2 s of it one stretch without a frame (the lawn alone 1.8 to 1.9 s),
and `land_ground` leaks a world a build. That is every build's cost in a big world today (a wall built, a lot the camera
settles on), not this package's to fix; a storey must not pay it.

**Measures** (`tools/bench/rs-storeys.mjs`, the village save continued, 1600 × 900):

| | dev profile | release, worker | release, main thread |
|---|---|---|---|
| PageDown: the ground storey drawn, from the key to the session's hook saying so | 8 to 9 ms | 25 ms | 30 ms |
| PageUp: the storey above drawn again | 11 to 27 ms | 11 ms | 41 ms |
| Lots built for the storeys | 0 | 0 | 0 |

(The times are the key, the frame that handles it and the hook's round trip, polled every 5 ms: a frame or two.)

**Continue to the game** (release, no `bench`; the HTTP cache off; this branch and `feat/render-rs` c675de4af built
in the same target and run in turn, three runs each, three rounds, the machine's load 4 to 7): 7.06 s on
c675de4af (6.34 to 7.62), **7.26 s** here (6.96 to 7.78), the medians of nine: +0.2 s; +0.5 s between the fastest
runs (6.34, 6.60, 6.66 against 6.96, 7.07, 7.20). The upper storey's models, maps, house and things are read and
built with the lot now (the TS reads them at load too); before, they were never read. Asking for the files six at a
time instead of one after the other was tried (7.31, 7.17, 6.84 s against 7.31, 7.13, 6.96 s in the same round): no
gain, dropped. (`rs-fit.mjs`' own figure on the release bench build, 8.1 and 8.8 s, was taken under other agents'
builds, load 20 to 40.)

**The lot** with every storey on the GPU, against the ground storey's alone: 168 templates and 179 copies (115 and
109), 67 maps (58), 13.5 MB of geometry (10.3) and 103.8 MB of maps (97.5). A storey in view costs its draws; a
veiled one none (hidden instances are neither drawn nor cast).

**A frame** (`render.mjs --client rs --presets medium --scenarios orbit-day --hud 0`, 1920 × 1080, vsync, worker, one
run of 15 s; the bench page's session has Floor 1 in view too, as the TS's bench has): 118.7 fps, frame p50 / p95 /
p99 8.3 / 9.0 / 16.5 ms, CPU 1.21 ms, GPU 4.36 ms (p95 6.10), 3,635 draws (44 in the sun's map), 6 passes, residents
0.40 ms. `p3-check.md`'s row of the ground storey: 119.2 fps, 8.3 / 8.8 / 9.3, CPU 0.94, GPU 4.45 (5.80), 3,432 draws
(40), 5 passes, residents 0.31. More is drawn: the upper storey, the three residents on it, and one of its two
mirrors' reflection (the sixth pass).

**wasm size** (release, `cargo client-loader`, no `bench`, gzip -9), against c675de4af built the same way in the same
target: `client.wasm` 14,538,768 / 4,965,347 → 14,567,245 / 4,977,302: **+28.5 KB raw (+0.20 %), +12.0 KB gzip
(+0.24 %)**. `client-shell.wasm` (205,343 / 82,379) and `client-ml.wasm` unchanged.

## 2. The opening camera

**Where the TS's angle comes from.** Not from the save and not from the home: from the warm-up. `buildSims` turns the
camera to the entry's side of every lot shown for the first time (`framingAlpha`: 0.12 pi off the line from the lot's
middle to its entry). In a big world `warmGame` then shows up to six more lots behind the loading screen
(`warmLots`: those adding the most kinds of wall, floor, opening and thing), each turning the camera the same way
about the home it stays over; the home comes back last **without** a turn, because the roaming camera has settled on
it meanwhile (`roamedTo`: "not a lot the roaming camera settled on"). The game opens at the last warmed lot's angle.
Traced on the TS client (`__camera()` sampled every 150 ms from Continue, the village save):

| alpha | what |
|---|---|
| -1.948 | the default orbit |
| 1.497 | the home, plot 32 (the value `p3-check.md` got from a port of `framingAlpha`) |
| 0.983, -3.479, -2.270, -2.000, -0.272 | warmed lots 1 to 5 (each value is its lot's own `framingAlpha`) |
| **-0.430** | warmed lot 6 (plot 21, 26 or 396: the same angle); then "home again", no turn; the game comes up |

2.5 s after the game is up the TS's camera starts watching on its own (the director): `p3-check.md`'s -0.430 was read
before that.

**Fix.** `lot_view.rs` `opening_alpha`: the home's `framingAlpha`, then in a big world each of `warm_lots`' (ported
already, `client-scene/src/focus.rs`, unchanged) in turn; the pose is set once, as the game opens. The Rust client does
not show the warmed lots (its pipelines are made before play): only the angle is taken from them. A game continued
from a stored save opens so; **a bench save's or a state's page keeps the default orbit** (`?bench=`, `?state=`:
the tools' pages pose from there, and `rs-session.mjs`, `rs-buildmode.mjs` and the others click where they laid their
steps out).

Measured (`rs-storeys.mjs`, both clients in one run): the TS -0.4296, 0.860, 24.00, (610.00, 0.00, 549.50); the Rust
client -0.4296, 0.860, 24.0, (610.0, 0.0, 549.5).

The TS's angle depends on the roaming camera settling on the home while the lots warm (it did in every run here; the
warm-up takes seconds). Where it did not, the TS would open at the home's own angle.

## Pictures

`bench-results/fix-a/storeys-release-worker/{ts,rs}/` (and `-main`; 1600 × 900, the same save, on both clients a
key pressed as the game comes up so the camera stays the player's, the picture 3 s later), side by side in `sheet/`
(`cargo shots sheet`):

- `open`: the game as it opens: Floor 1 cut away over the ground storey, from the same side on both. Before:
  `three/bench-results/rs-p3/shots/sheet/1-game.png` (the ground storey from another side).
- `ground`: after PageDown.
- `rs/build-upstairs`, `rs/bought-upstairs`: Build mode on Floor 1 (the grid and a chair in hand on the upper floor;
  the chair bought there).
- `night/sheet/night.png` (dev profile): both run on to 21:15, Floor 1 in view: upstairs dark (the sleepers' lamps
  out), the kitchen below lit, on both.

**The agreed difference is not met by these pairs, and not because of the storey or the side**: `cargo shots
compare` gives `open` a mean of 24.2 of 255 and `ground` 25.0 (99.4 % of pixels over 2). The Rust picture is 0.70 of
the TS's brightness over the whole frame at this hour (18:00) on the game's page: the lawn (34, 49, 19) against
(53, 71, 35), the road (33, 34, 34) against (47, 48, 49), the house (69, 63, 50) against (97, 90, 74);
`p3-check.md`'s pair of the same moment has it too (the whole picture (66, 65, 45) against (82, 86, 65)). Besides:
these are not held poses (the clocks differ by up to a minute, the residents stand where they are), and the HUD
differs (portraits, the cards' widths). `reference.md`'s numbers are taken at the bench's held poses and hours; what
the pairs here show is the same storey from the same side. The tone at dusk on the game's page is an open point
(below).

## Checks

- `tools/bench/rs-storeys.mjs` (new, README row): 15 checks, all passing on the release bench build in the worker
  and on the main thread (`--thread main`), and on the dev profile.
- `tools/bench/rs-fit.mjs`: **46 of 46 in the worker and 46 of 46 on the main thread**, on the release bench build
  (`cargo client-loader --bench`) and on the dev profile. Its Build steps were laid out from the default orbit's
  side: it now puts the camera there before them (`__camera({ alpha })`), and a comment was put right; nothing else
  changed.
- Also run on the dev profile: `rs-session.mjs` 52 of 52, `rs-hud.mjs` 43, `rs-overlays.mjs` 13, `rs-buildui.mjs`
  38 of 38 (these four before the mirrors' glass was taken out with its storey and the basement's stairwells were
  left out; not run again after), `rs-buildmode.mjs` 35 (after; with `debug-states/` written). No WebGPU validation
  message, panic or mirror error in any of them.
- Tests: `contents::tests::a_veiled_copy_stays_out_of_sight_until_the_veil_lifts` (on the GPU: shown or hidden under
  the veil, as last told once it lifts), `lot_view::tests::a_game_opens_at_the_angle_the_ts_opens_it_at` (the home's
  side; a big world's last warmed lot's; a lot entered at its middle does not turn). `cargo test -p
  client-render` 227 in the library (8 ignored) and its test files, `-p client-game` 48 (1 ignored), `-p client
  --features bench` 3. clippy `-D warnings --no-deps` clean on `client-render` and `client-game` (all targets) and
  `client` (wasm32 with and without `bench`; native all targets with `bench`); `cargo client-loader` builds the wasm
  on the dev and the release profile.
- After each merge of `feat/render-rs` (b7d2f7967, then ee1dbc936; dev profile): `rs-storeys.mjs` all 15,
  `rs-fit.mjs` 46 of 46 in the worker and 46 of 46 on the main thread. After the first: the tests (228, 49 and 5
  now) and clippy as above; after the second: `client`'s tests and clippy on wasm32 with `bench`. The measures above
  are of the branch before the merges.

## Changed outside the lot view (the smallest that worked)

- `client-render`: `gpu/instances.rs` (`set_veiled`), `lot.rs` (`set_veiled`, `set_rooms`: the lot keeps its room
  mask's map; the placement of each mirror glass), `mirrors.rs` (`set_hidden`), `contents.rs` (each copy's storey,
  `set_storey`, `storey_of`, `pick::Storeys for PlotView`), `interact/mod.rs` (`lift`), `interact/ghost.rs`
  (`storey`).
- `client-game`: `session/hooks.rs` (`__world`: `storeyDepth`, `basement`).
- `tools/bench/rs-fit.mjs` (the camera's side before its Build steps), `rs-storeys.mjs` (new), `README.md` (a row).
- `render-plan/p3-fit.md` and `p3-check.md` are not edited (other fixes edit them): gap 1 and gap 2 are as said here.

## Open points

- **The basement in view is drawn as the ground storey** (`__osw.session().storeyDrawn` 0 with `storey` -1; the bar
  says Basement): the pit (`buildPit`), the ground dug away over it and the light underground are not wired
  (`RoomsBlock::set_dig` and `set_under_light` have no caller, `ground_dig` is not a drawn pipeline, the depth passes
  do not discard: H-03's and H-05's open points). For the same reason stairs down to a basement leave the ground's
  floor whole (the TS opens it onto a shaft). Marked `shortcut:` in `LotView::storey` and `house.rs` `stairwells`.
  The village home has no basement (no wall on its basement rows); the world has the rows, so PageDown from the
  ground goes there on both clients, where the TS shows the dug pit and the Rust client the ground storey.
- **From the town view the house does not stand whole** (`townWhole`: every storey, walls up, the roof on): the lot
  view had no such rule before either, and the viewed lot's roofs are not drawn in any wall mode (S-01).
- **Any build of a lot in a big world takes seconds** and one long frame (above; on the dev profile, the release
  not measured): a wall built upstairs or down, a thing bought, a lot the camera settles on. Found while measuring,
  not fixed (the lawn, the land, the water and the plants are laid out again in every build; `land_ground` leaks a
  world each).
- A bench save's page opens at the default orbit (above), the TS's bench page at its framing: the tools hold their
  own poses on both.
- **The game's page is darker than the TS's at dusk** (0.70 of its brightness at 18:00 over the whole frame, above):
  not looked into here (the hour's light, the exposure or the preset the page opens with), and it keeps any pair
  taken in play far from `reference.md`'s numbers.
- The windowless rooms' tiles (`Scene::dark`) are still not marked on any storey (H-03's).
- Not run: Firefox, Safari, touch; a house of three storeys; a flat (a closed part's lid: `placeLids`).
