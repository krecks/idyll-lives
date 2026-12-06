# FIX-P4-A The P4 check's open points no package covers

Branch `p4fix/open` (worktree `idyll-lives-worktrees/p4fix-open`), from `feat/render-rs` d01b5751c. Not a plan row:
`render-plan/p4-check.md` "Still open" 4, 5 and 6 (and the look part of 4). M3 Pro, Chromium headless on the real GPU,
this worktree's own Vite server (port 5977, started and stopped by each tool), the dev bench build (`cargo
client-loader --dev --bench`, built on the M1); other agents' builds and benches ran on the machine meanwhile. Pictures
and logs in `bench-results/p4fix/` (git-ignored).

**Result: partial.** Met: the Rust New game is seeded (the same `--seed` makes the same world twice; the same
`--code` makes the TS's world, households and figures), the camera opens a New game at the TS's angle, the four look
differences are gone, `create.mjs`'s timeout is explained and the tool fixed. **Not met:** the same `--seed` does not
give the TS's world on the Rust client (the TS's land seed is its page's 2,854th `Math.random` draw; section 1), and
the camera's target does not stand on the ground under the home (2.84 m higher than the TS's here: the lot view has
no built land surface yet, R-13; section 2).

## Files touched (for the merge with U-07B, `p4/setup-ui-2`)

| File | What | Shared with |
|---|---|---|
| `crates/client/ui/src/screens/setup/mod.rs` | `land_panel`'s place items (glyph over the name, today's looks), `PLACE_GLYPHS` and `place_glyph` (new, after `land_panel`), `face` (round, ringed, shadow), `offer` (a `narrow` argument, today's width, the cards in a grid), `card` (faces overlapping, the village badge) | U-07B (its hunks: `Offer`, `Ask`, the constants, `home_panel`; none of these functions) |
| `crates/client/app/src/main_loop/setup.rs` | `roll` drawn from `?random=` (`DICE`, `random`), set in `NewGame::open`; the town name's dice the same | U-07B (its hunks elsewhere in the file) |
| `crates/client/app/src/main_loop/lot_view.rs` | `opening_alpha` called without the warmed lots for a New game (3 lines) | - |
| `crates/client/logic/src/bench_flags.rs` | `random_flag` and its test | - |
| `crates/client/shell/src/mirror.rs` | an `<img>` mirrored with `opacity:0` (2 lines) | - |
| `tools/bench/create.mjs`, `tools/bench/loading.mjs`, `tools/bench/README.md` | below | U-07B (`create.mjs`: its hunks are the stage's) |

## 1. New game seeded

**Before.** The Rust client's New game drew its seeds from its worker's `Math.random` (`roll()`); the tools seed the
TS page's `Math.random` with an init script (`lib/browser.mjs` `seeded`), which the client worker never runs, so every
run was another world.

**Now.** The page's `?random=<n>` (`bench_flags::random_flag`; not `?seed=`, which is the simulation's own dice) seeds
New game's dice with the tools' own generator, `mulberry32(n ^ 0x9e3779b9)`, drawn as the TS's `roll` draws (`(r ·
2^31) >>> 0`): the land's seed on opening, Another land, another place, Propose again, Build again, New neighbours
and the town name's dice. `create.mjs` and `loading.mjs` (`--client rs`) pass their `--seed` as `random=`. Each New
game in a page starts the stream again (the same world each time).

**Not the TS's world for the same `--seed`.** On the TS the land's seed is the page's 2,854th draw (seed 7 gives
`country-lrstm-j4r8ws` in every run: PlayCanvas and the menus take 1,923 draws before the menu is up, the rest before
step 1 rolls). The Rust page draws nothing before, so the same `--seed` gives another world on it
(`country-lrstm-yw1ob8` for 7). Copying the TS's count would tie the RS to PlayCanvas' internals, so it is not done.
The same world on both is asked by the world's code, which both clients take from `--code` (`?code=`; a bare number:
the land's seed): G-07's equal generation then holds through the five steps. `create.mjs` now says the code made and
step 4's first households, so a run shows which world it had.

| Run | World | Step 4 |
|---|---|---|
| RS `--seed 7`, run 1 | `country-lrstm-yw1ob8` | 23 cards of 39 households, 71 portraits: Babics, Chengs, Rostamis, Bakkers, Martins, Kondos… |
| RS `--seed 7`, run 2 | `country-lrstm-yw1ob8` | the same |
| TS `--seed 7` | `country-lrstm-j4r8ws` | 24 cards of 40 households, 71 portraits: Maliks, Avetisyans, Lims, Batistas, Fischers, Moreaus… |
| RS `--code country-lrstm-j4r8ws` | `country-lrstm-j4r8ws` | 24 of 40, 71 portraits, the same households in the same order; 397 homes, 118 residents, 357 for sale on both |

## 2. The camera after Move in

**Cause.** `opening_alpha` (FIX-P3-A) takes the last warmed lot's angle in a big world: traced on a Continued save, the
TS's roaming camera has settled on the home by the end of its warm-up, so "home again" does not turn it. After a New
game's Move in it has not: the TS frames the home again and opens at the home's own angle. Traced on the TS (`?debug`,
`__camera()` every 50 ms from Move in, `country-lrstm-j4r8ws`, the Maliks): the default orbit -1.948, the home 2.5746,
the six warmed lots 1.2338, 2.7646, 0.1099, -0.4296, -0.4296, 2.2575, then the home again **2.5746**, the game up. The
Rust client opened at 2.2575 (the sixth lot's), from the side of whatever stood there: in the P4 check's world a
neighbour's roof over half the home.

**Fix.** A game with no stored save yet (a New game's, `Opened::meta.id` empty) opens at the home's own angle; a
continued one as before.

| | TS | RS before | RS after |
|---|---|---|---|
| alpha, beta, radius | 2.5746, 0.86, 24 | 2.2575, 0.86, 24 | **2.5746**, 0.86, 24 |
| target | (280.5, **-2.84**, 682) | (280.5, 0, 682) | (280.5, 0, 682) |

Pictures: `loading-ts/game-webgpu-1.png`, `before-loading-rs/…`, `after-loading-rs/…` (3 s after the game is up).

**Left: the target's height.** The TS's target stands on the ground under it (`targetGround`: the land drawn from a
height field less the datum, here 2.84 m under the floor), so its eye is 2.84 m lower and the home a little larger and
lower on screen. The Rust lot view has no built land surface yet (R-13's shortcut in `lot_view.rs`: no pads, the datum
0), so there is no ground to stand the target on; wiring the camera's `CameraWorld::land` to the landscape was tried
and reads nothing until that surface is built (taken out again). With R-13's surface, `Folk` gets `land` and
`height_field` from `LandscapeLayout::height_at` less the pad.

## 3. The step pairs' looks

| Difference (P4 check) | Now |
|---|---|
| Step 4's offer in one column (TS two) | The offer as wide as today's (`clamp(340, 38 % of the view, 700)`, 570 px at 1920 × 1080) and its cards in as many columns of at least 240 px as fit (`repeat(auto-fill, minmax(240px, 1fr))`: 2 at 1920 and 2380); "Create your own" across them. A narrow window keeps the column it had |
| Square faces (TS round) | They were round: the square was the mirror's `<img>` (the tools wait for `.face img`), an image with no picture, which Chrome draws as a broken image's grey frame over the canvas. Mirrored images are now `opacity:0`. Faces are today's 40 px, ringed in white over a small shadow, each over the one before by 12 px |
| No "village" badge | The green `village` pill after the street and place |
| No place icons | Today's nine glyphs (`CreateLand.svelte`'s SVG paths) in a 50 × 30 well over the name; the place items in today's looks (white and accent-ringed when chosen, the surface at 40 % else). The countryside's tree crown had two arcs under one letter, where the rasteriser stops: written with a letter each |

Pairs: `create-ts/step1-…`, `step4-…` (TS) and `before-create-rs/…`, `after-create-rs/…` (RS), the same world
(`--code country-lrstm-j4r8ws --keep-place`), 1920 × 1080. Not compared by the shot metric: the TS's steps have the
town stage behind them, the RS's the menu's backdrop (U-07B's stage), so the difference is the stage, not these parts.

Still different (not in this row): the eyebrows are not upper-case, the lede is not italic, "Create your own" is not
today's dashed accent card (Creation is not built), the price band's `$` are green (today's gold `#8a6a1f` on a grey
pill), Play is a white button (today's accent-soft pill), the world code is not set in a monospace face.

## 4. `create.mjs`'s edit session on the TS timed out

**Finding: expected game behaviour, a tool bug.** The TS's Problems list
(`townedit/problems.ts` `roadWayIssues`) marks one-way streets that leave homes or streets with no way in or out as
**blocking**, and a blocking problem shuts step 3's way on ("Mend the problems in red first") and step 2's. The
tool's sessions draw a one-way street in step 2 (made an avenue) and in step 3 put down, move and remove lots and
streets where the screen offers them; together they can cut streets off, and the tool then pressed Back and waited
120 s for a "Build the town" / "Choose a household" that the game rightly keeps shut. The game says so: in the P4
check's log, `edit: 12 edits, …; problems: 1 blocking (One-way streets leave 3 homes unreachable)` just before the
timeout. Step 2's check of the layout alone said 0 blocking each time; the cut appears once step 3's edits (a street
removed with its lots, the streets drawn) change the network.

Three TS runs here (`--shots 1,2,3,4,layout,edit`, seed 7):

| Run | World | End of the edit session | Way back and on |
|---|---|---|---|
| 1 (tool as it was, then with the undo after the one-way street only) | `country-lrstm-j4r8ws` | 1 blocking: "One-way streets leave 3 homes unreachable" (none right after the one-way edit) | timed out at step 4's "Choose a household" (the way on shut) |
| 2 (undo at the session's end, bound by the edits left) | `country-lrstm-c6i15w` | 1 blocking: "… leave 1 street unreachable"; 7 edits undone, still blocking (the bound shrank with the edits: fixed) | not tried, said as a fault; step 4 then timed out the same way |
| 3 (final) | `country-lrstm-j4r8ws` | 0 blocking (the strokes fell elsewhere) | **back to step 2 and on again: the town kept with its 13 edits**; step 4 23 of 39, Show others; 1 fault, "nowhere on screen for a village" (the world has no room; as in the P4 check) |

**Fix (tool).** At the end of step 3's session, while a blocking problem is left, the last edit is undone (as many as
the session made), each said; if one is still left the way back and on is not tried and that is a fault, not a
120 s timeout. Not seen undoing a real blocking problem to the end (run 3 had none; the strokes depend on where the
camera stands), so it is checked by run 2's log only as far as the loop ran.

Two things found on the way: the TS's `--seed` is not always the same world either (run 2 made
`country-lrstm-c6i15w` with the same flags; the land's roll comes after a number of draws that a page's timing can
change), and where the session's strokes fall depends on the frames, so its edits differ run to run. Not TS game
bugs; no TS code changed, no pins touched.

## Measures

| | TS | RS |
|---|---|---|
| Step 4 (`create.mjs`, `country-lrstm-j4r8ws`): cards / portraits in view / all | 1,487 / 3,323 / 4,008 ms (24 cards, 71 faces) | before 736 / 2,629 / 2,834; after 417 / 1,388 / 1,694 ms (24 cards, 71 faces; the machine shared) |
| Opening camera (alpha) after Move in | 2.5746 | before 2.2575, after 2.5746 |
| `rs-fit.mjs` | - | 46/46 in the worker, 46/46 on the main thread |
| `rs-setup.mjs` | - | 24/24 (worker) |
| `client.wasm` release, gzip / raw | - | 6,439,088 / 18,847,178 B (baseline 6,437,234 / 18,834,401: +1.9 KB gzip, the glyphs and the layout) |
| `client-shell.wasm` release, gzip / raw | - | 89,602 / 227,354 B (baseline 89,583: +19 B; 398 B left under 90,000) |

Tests: `cargo test -p client-ui screens::setup` 4/4, `-p client-logic bench_flags` 5/5 (1 new); clippy `-D warnings`
on `client-ui`, `client-logic` (all targets), `client` on wasm32 with and without `bench`, `client-shell` on wasm32.
Chrome's WebGPU (rs-fit, rs-setup, create, loading): no validation message, panic or page error.

## Open points

- The camera's target on the ground (above, 2): needs R-13's built land surface in the lot view.
- The rest of the look differences in section 3's last paragraph.
- RS and TS worlds are equal for the same `--code`, not for the same `--seed` (section 1).
