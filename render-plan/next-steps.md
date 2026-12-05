# Next steps (written when a workflow ends; nothing here starts without the owner's go)

## After SW-CRATE (merged 2026-11-30, de838b187)
- ~~RUST-PLAN.md 1.4 still says client-shell holds `sw_main`; it is now in `crates/client/sw` (`client-sw`). Update the plan text.~~ (U-08E: already right since 60cdc7d0b.)
- Optional: shrink the worker module (19.4 KB gzip: wasm-bindgen-futures, allocator, closures).
- Hard reload outside Chromium and a Safari run stay unchecked (no driver for it here); fold into T-06's browser pass.

## After U-07B (partial, merged 2026-11-30, 00a4035bb)
- Still missing for P4: the 3D stage for steps 1-2; the land palette, brushes, LandHost in the lot view and `__land` (then `land.mjs` on RS); the town editor with its cards, ghosts and Problems list; Creation (CreateHousehold). Then D-02's `__land*` / `__townEditor` hooks.
- ~~TS/RS pairs of the New game steps once FIX-P4-A seeds the RS New game.~~ Done for steps 3–5 (U-07C, `--code`): not inside the line; differences listed in its notes.

## After T-03B (accepted, merged 2026-11-30, 4d895266b)
- Nothing required. Notes list small follow-ups (blend-analysis tag list hard-coded from the TS).

## A-05B (bundle.json in the client): ended its turn while a build ran, nothing committed
- Done: finished by a second agent, merged 2026-12-01 (see below).

## After FIX-P4-A (partial, merged 2026-11-30, 1bc44a539)
- Same `--seed` gives a different world on RS than on TS (the TS land seed is the page's 2,854th Math.random draw); use `--code <world code>` for TS/RS pairs, or make the RS page draw like the TS before the roll. TS's own `--seed` is not fully repeatable either (1 of 4 runs differed).
- After Move in the RS camera aims at y 0, the TS's 2.84 m lower at the ground under the home: needs R-13's built land surface.
- ~~Remaining step look differences: eyebrows not upper-case, price band colour, Play button style, "Create your own" card.~~ Done (U-07C).
- ~~create.mjs: the undo-to-the-end path for a blocking one-way problem never ran to completion; check it once.~~ Done (SMALL-1): ran to completion on the TS (7 undos, the town kept), no tool change.
- client-shell is 398 B under its 90 KB budget again before SW-CRATE's cut (SW-CRATE merged after: re-measure).

## After D-02B (partial, merged 2026-11-30, 154a6d5c2)
- ~~newGameReport, `?debugReport=<name>`, F8 outside a game (menu, crash screen)~~: done in D-02C (render-plan/notes/D-02C.md).
- Land and editor hooks wait for the rest of U-07 (see above). Not every tools/bench script was run on /rs/ (check, room, gameplay, rs-debug, rs-fit were).

## After FIX-SMALL (partial, merged 2026-12-01, 514241b64)
- Dev pages: poses and poses-close (2 of 37 sets) not ported; creator stage colours (R-20) darker/more saturated than the TS (7-8 mean). (Running as FIX-DEV since 2026-12-01 00:40.)
- town-day stays at 7.9 mean: the TS's menus' town lays its paving flat under the land (a TS fault); decide whether to fix the TS or accept the difference.

## P2-GPU and P2-FAR: stopped by the owner 2026-12-01 00:20 (Fable → Opus), not merged
- WIP committed on `p2fix/gpu-budget` (197a545b0) and `p2fix/far-draws` (9542ad9ce); worktrees kept. Each notes file starts with where it stopped.
- To finish (Opus): re-run tests, clippy, wasm build, picture pairs, one High timing round; fill in the placeholders; merge.
- Stopping p4-rest also dropped its last two steps: the `cargo fmt` pass over the client crates and the second P4 check (check:P4b). Both still to run.

## After A-05B (accepted, merged 2026-12-01, 13af0d3ec)
- ~~The Vite/Pages build's `/rs/` is still unstamped (`?v=dev`) and reads no bundle: one replace in `vite.config.ts` (or settle it at the switch, X-01).~~ Done (SMALL-1): stamped; `rs-sw.mjs` 13/13 on a Vite build.
- [x] (U-08B) Nothing calls `Stream::reprioritize` yet: the menu's background stream goes in plan order, not ranked by the session's lot as in the TS.
- ~~The stream pill has no progress bar under the percent.~~ Done (SMALL-1), TS/RS pair; the fill is not eased.
- ~~client.wasm read 7.3 MB gzip / 21.5 MB raw in this run (6.47 / 18.9 after U-07B): check which build that was and what grew.~~ Done (SMALL-1): the bench build (`bench,dev`); release is 6.55 / 19.1 MB, baseline moved.
- Safari not opened; the 20 s stall checked in Chromium only.

## After T-05B (accepted, merged 2026-12-01, 2b517701d)
- Pages site 716 MiB with both clients (limit 900 MB); about 425 MB once the TS client is removed (X-02).
- pages.yml fixed: it now runs `cargo ml-pack` (the Rust client would have shipped without its models) and no longer builds the wasm twice.
- Open: the GitHub runner's run time for the whole Pages job is unmeasured (a cold build took ~28 min on the loaded M1).

## After D-02C (accepted, merged 2026-12-01, 353808f3c)
- client-shell.wasm 84,000 B gzip: CI's 2 % check fails above 84,053 (53 B left; the 90 KB budget is fine). Run `tools/ci-wasm-size.sh --update` with the next shell change.
- ~~The client thread's stack is close to its 1 MB limit in `ShellUi::frame`: a `NewGame` is ~157 kB because its stage holds a whole `LotView` inline. Box the stage's LotView (New game screens' owner).~~ Done (U-07C): 37 kB.
- newgame.json is Rust's own form (serde drafts), so TS and RS cannot open each other's step reports; `site`/`shown` stay null until step 1 shapes land. `?thread=main` not run for rs-reports.

## After FIX-DEV (partial, merged 2026-12-01)
- ~~All 37 dev sets made and compared; poses-close 6.19 % over 8: the quilt over a sleeper (`blanket.wgsl`) has no quilting texture.~~ (U-08C: 1.42 / 4.50 %, poses 1.30 / 3.97: inside)
- Creator stage still outside the line (male 4.33 / 9.8 %, female 3.96 / 8.5 %): head turn, eye direction, beard fringe, collar (outline, not colour). (U-08C: the studio's residents now see the stage camera; the head turn and gaze left are the idle glances' phase on each page's own clock: needs a held clock on both dev pages.)
- Studio colour cause fixed (Soft instead of the setting, no sky file, missing fill/rim lights): previews now inside the line. ~~A portrait drawn before the sky file arrives keeps no reflections until asked again. In-game portraits and catalog pictures not compared.~~ (U-08C: drawn again once the sky is in; previews 0.86 / 1.9 %, catalogue 1.03 / 2.2 %; step 4's faces on their skin tint as the TS's)

## After U-07C (rest of U-07 items 1–6, branch p4/setup-small, not merged yet)
- Done: the four step looks; TS/RS pairs of steps 3–5 (`create.mjs --shots …,5`, `--code`); lot tags at their measured size; `busy()` counts the town view's far houses and the sky file; step 5's fill only on change (0 fills idle, was ~11 ms a frame); the stage's LotView boxed (NewGame 37 kB); step 4's stage framed beside the cards as the TS's.
- Pairs still outside the line (step 4 14.5 / 35 %, step 5 27.7 / 38 %): lot highlights (R-18), the stage's home drawn whole past TOWN_FROM, step 5's tags (TS: only chosen/home/hovered) and panel, tag looks, the menus' town as a game's lot view.
- The footprints flash and the "nearly black" walls were not reproduced as described; the late sky file (5.5 mean when it lands) is fixed.
- rs-setup's "buildAgain" lap reads ~20 ms in every build (baseline too): check whether the way on is live while a town is built again.

## After P2-FAR (partial, merged 2026-12-01, 9d7554cf5)
- 783 m High: 2,802 → 910 draws (TS ~1,050), pictures unchanged; the plan's 250 not met. To get there: join the land's tiles far off, leave the viewed lot's own things out of the town view (~250 commands), the models' copies in one region for the town (~250).

## After P2-GPU (partial, merged 2026-12-01)
- Medium GPU 3.0–3.2 / 3.3 / 4.0 ms against the budget 2.4 / 2.7 / 2.6 (TS 4.58 / 4.77 / 5.99); one quiet A/B round of the nine cells still to take.
- Overview shot 3.59 mean / 9.9 % (line 2 / 5 %). ~~Gate swings and parked rides not started. `post::tests::medium_draws_its_chain` (native GPU tests) not run on this tree.~~ (U-08D: gates and parked rides built; the native GPU tests pass.)

## After U-07C (accepted, merged 2026-12-01, 39b8a5989)
- Step pairs with `--code` still outside the line (step 4 14.5 mean, lot shot 18.1): lot highlights, the stage's home drawn cut away instead of whole, step 5 tags every house for sale (TS: three lots), tag looks, the menus' town drawn as a game lot view.
- rs-setup.mjs's Build again lap reads under 50 ms on every build: the tool or a live way on during the rebuild; not found out.
- client.wasm release 6.74 MB gzip (baseline moved to 6,738,041).

## After check:P4b (2026-12-01, render-plan/p4-check.md, bench-results/rs-p4b) — P4 not met
Large (needed for P4):
- Town editor: layout and town editing, ghosts, cards, Problems list, `__townEditor`; then create.mjs's layout/edit sessions on RS. **U-07D (partial, 2026-12-01, `p4/town-editor`)**: step 3's editor, cards, ghosts, Problems, undo and `__townEditor` built, create.mjs's edit session runs on RS; left: step 2's tools on U-07E's land stage (and the layout session), showing an edited town takes a new game (7–9 s, TS 1–2 s), the flats close-up and step 2's "Two roads called …" after step 3's streets (render-plan/notes/U-07D.md).
- ~~Steps 1–2 stage + "Shape the land": land palette and brushes, `__land`, LandHost in the lot view; then land.mjs on RS.~~ Done but the pairs (U-07E, partial: see below).
- ~~Creation (CreateHousehold) and its "Create your own" card.~~ Done (U-07F, `p4/creator`): plays through Move in on RS, `rs-creator.mjs`; pairs not inside the line (the town behind, the stage's resident), listed in its notes.
Medium:
- ~~Step 5 as the TS's: chips, neighbours, rates, area chips, Within savings; tag only the lots the TS tags (RS tags ~60). Lot highlights (R-18).~~ (U-07Q, partial: built as the TS's; the pairs not inside the line, render-plan/notes/U-07Q.md.)
- ~~Step 3 on RS 8.7–9.9 s vs TS 5.5–6.9 s (it builds the 3D stage).~~ Done (U-07T, `p4/step3-speed`): RS 5.4–5.5 s median (both thread modes) vs TS 6.7 s on the `--code` world, 5.7 vs 7.7 s on a city; same pictures (render-plan/notes/U-07T.md).
- ~~RS town-day GPU 11.7–11.9 ms (P2-FAR measured 8.8), frame p99 250–265 ms, residents 26–42 ms a frame: find out (P2-GPU merge or load).~~ (U-08D: residents posed in the menus' town; none now, p99 31 ms, residents 0.27 ms; the GPU's extra is P2-GPU's whole trees, kept for the look.)
Small:
- ~~Close-up after Build again fails at 2380×1546 (1 of 1 worker, 2 of 4 main): cause not found.~~ (U-07N: the tool's; the hovered lot's tag came up under the pointer between its move and its wheel and took the wheel; `closeToRs` waits for it and moves off: 6 of 6 clean in both thread modes, was 8 of 9 failing.)
- ~~Same `--code` gave a different town at step 2 in create.mjs (TS Mere Lake ~243 homes, RS Still Lake ~305); loading.mjs gave the same household.~~ (U-07I: neither step 2 rolls differently; `create.mjs`'s arrow key in step 1 left `--code`'s world for a new place whose land seed is each client's own dice. The code is typed back now: Silverfield, ≈ 397 homes, 57 roads on both.)
- ~~One bedroom after Move in differs (TS dark floor and bed, RS light); creator stage beard seam~~ (U-07M: the windowless room kept out of daylight, as the TS; the wisps drawn as the TS draws them: whole, lit one-sided); ~~step 1 world code not monospace, flavour line not italic~~ (U-07E); ~~rs-setup.mjs's buildAgain lap reads 25 ms (tool)~~ (U-08E: the tool, step 3's panel still in the mirror; 4.4–5.4 s now).

## After U-07E (partial, branch p4/land-shape, not merged yet; render-plan/notes/U-07E.md)
- Done: steps 1–2 on a land stage (the landscape alone, with the whole land's grass), Shape the land (palette, brushes 1–120 m, undo/redo/reset), the land as shaped taken to step 2 and into the game, Build mode's Land tab in the game (LandHost in the lot view: survey, strokes sent and paid, undo refunds), `__land`/`__landDebug.settled` in step 1 and in the game; code in monospace, ledes italic. `land.mjs --client rs` runs to its end with 4 faults; strokes faster than the TS's.
- Open: ~~the range's ghost (canvas and `svg.ghost path`: a shell mirror kind)~~ (U-07P); ~~the street on a surface shared with the landscape (R-13: land.mjs's 3 street faults)~~ (U-07U); earth on built land in the game (settleLand, land bridges: G-12/G-04's shortcut) and woods grown again after a stroke in the game; step 1 pairs 4.5–6.3 mean / 10–20 % (grass and leaves' pixels, softer picture, mono glyphs, the way on's glow); step 2's road meshes and zone outlines (with the town editor's package).
- client.wasm +97 KB gzip (6,835,281; under CI's 2 %); client-shell −167 B gzip (hooks take five arguments; a duplicate log line gone).

## After p4-large (2026-12-01: U-07D partial, U-07E partial, U-07F accepted; all merged, c9c206f3e)
Needed for P4:
- ~~Showing an edited town at step 3 makes a new game each time: RS 7.3–9.1 s vs TS 0.7–2.4 s. Update the stage's town in place instead.~~ **U-07H (partial, `p4/town-in-place`)**: taken on in place (street, ground, lawn, far houses; the camera kept), 2.5–3.1 s vs TS 0.7–2.4 s: the simulation's new game of the edited town is 1.3 s of it (sim-core `objects_reaching` O(n²)); "move a lot" still builds the lot in view (6.6 s). A resize no longer blackens the town (contact map). render-plan/notes/U-07H.md.
- create.mjs edit session's 2 RS-only faults: ~~the flats not put down after the close-up~~ (U-07H: put down in both thread modes, the edit session run on the main thread too); ~~back to step 2 lists "Two roads called Birch Street"~~ (U-07G: fixed in both clients). Edit session on the main thread not run.
- ~~Step 2's layout session: the town editor's tools on U-07E's land stage, the zones overlay, road meshes and zone outlines; then create.mjs's layout session on RS.~~ Done (U-07G, `p4/layout-session`): `create.mjs --shots 2,layout` runs clean on RS in both thread modes; step 2's pairs 6.7 / 12 % at 1920 × 1080 (was 23.5 / 59), ~~the narrow layout (740 × 1000) not the TS's~~ (U-07I: 6.2 / 14 %); left in render-plan/notes/U-07G.md (Move the town, the roads' light edges).
- land.mjs's 4 faults: ~~the range's ghost (`svg.ghost path`: a shell mirror kind)~~ (U-07P: mirror kind `PATH`, the ghost drawn in the land view's overlay; client-shell +302 B gzip, 84,136 B) and ~~3 "street isn't on the landscape's surface" (R-13's shared surface)~~ (U-07U: clean in both thread modes).
Look (pairs outside the line):
- Step 1 4.5–6.3 mean / 10–20 %, step 2 ~~23.5 / 59 %~~ 6.7 / 12 % (U-07G: land 4.3, panel 12.9; ~~740 × 1000 61–71: no narrow layout~~ U-07I: 740 × 1000 6.2 / 14 %, the narrow layout as the TS's), editor pairs 7.2–11.8 / 15–27 % (4 outliers, the camera far out after a remake), Creation 7.8–9.5 / 19–27 %: mostly the stage's town renderer (grass and leaf pixels, softer picture), the stage's resident (R-20). **U-07L (partial, `p4/stage-look`)**: the stage's causes fixed (no town ground map in the menus' town: the pale paving gone; the streets' sidewalks on step 2's land: the roads' light edges; the way on's glow; the tags' dot colours; step 3's making panel over the layout's land, not an empty sky): step 1 4.5 / 7 %, step 2 6.6 / 12 → 5.5 / 10, step 3 10.2 / 18 → 9.9 / 16 (its making panel 48.9 → 15.5), editor 7.5–8.3 / 15–17 %. Left: step 3's towns name other places (the generator), ~~the grass's gusts at each client's own wind time~~ (U-07N: `create.mjs --wind`; held, the pairs move ≤ 0.3 of the mean: not the gap), the land 1.4–2 of 255 lighter (not found), the panel's text; render-plan/notes/U-07L.md.
Game:
- ~~Earth on built land refused in the game's Land tab (raise across the road 0 m, TS 0.57); woods not regrown after an in-game stroke.~~ (U-07I: settled under the town and bridged as the TS; `land.mjs --client rs` raise across the road 0.44 m, lower under the home 1.67–1.73 m, TS 0.44 / 1.66 on the same world; the woods grown again in 17–19 ms.) Creation inside a running game not built.
Sizes:
- client.wasm 7.21 MB gzip (+4.7 %, editor rules linked in; baseline moved), budget 10 MB. client-shell 83,834 B.
Older open points above (step 5 as the TS's, step 3 speed, town-day GPU, the small ones, P2 leftovers) unchanged.

## After p4-editor-2 (2026-12-01: U-07G partial, U-07H partial; both merged, 811ad1128)
Needed for P4:
- ~~Edited town shown at step 3: RS 2.5–3.1 s vs TS 0.7–2.4 s.~~ U-07J (p4/edit-speed): `World::new` 1,128 → 410 ms native (objects placed by cell), the town taken on a part a frame with the lawn and street only where they changed, "move a lot" in place (6.7 → 1.5 s). RS 1.03–2.05 s vs TS 0.68–2.48 s (medians): a street removed faster than the TS, build-up level, lot edits still 0.1–0.35 s behind; relay frames 0.1–0.45 s. Left: the sim new game in wasm (~0.5 s), `Ground::relay` in one frame, the street's static parts planned whole when a road changes (render-plan/notes/U-07J.md).
- ~~Re-run create.mjs's edit session (both thread modes) on the merged tree.~~ Done 2026-12-01 on 692833cd6 (release bench, `--code country-lrstm-j4r8ws --keep-place --sizes 1920x1080 --shots edit`): worker and main thread run to the end, back in step 2 with 0 problems, the town kept with its 10 edits (TS 9). Both RS and TS end with the same 3 faults, all of this world (no village site on screen, no civic spot, Cedarwood Lane built up with nothing). Town shown 2.5–3.3 s (TS 0.7–2.8), move a lot 6.6 s (TS 1.4). One worker run lost the GPU device at its first shot ("A valid external Instance reference no longer exists"); the rerun was clean: watch for it.
- ~~Step 2 "Move the town" not built.~~ (U-07K: built as the TS's, with its question; `create.mjs --layout …,move` clean on RS in both thread modes, the same site and layout as the TS.)
Look:
- Step 2 pairs 6.7 / 12 % (was 23.5 / 59); edit pairs 6.3–8.1 / 11–15 %; flats close-up 17–19 / 41–43 % (TS and RS put a different building in a different spot). 740×1000 edit pairs 61–68 mean (narrow layout: U-07I's item e).
Other:
- ~~RS "Beside streets only" is `[role="checkbox"]` (no checkbox input in the shell mirror without growing the shell).~~ (U-08E: an `<input type="checkbox">`, shell +195 B.)
- ~~The lot in view's things keep the old game's ids after an in-place update (harmless on the paused stage).~~ (U-08E: renumbered.)
- Fixed on the way: contact map black after a resize (roads, water, houses dark in the game's town view too); clouds' shadows still in the menus' town.
- ~~Full workspace nextest (78fb462bb): 3,709 / 3,711; sim-core `content::load::refuses_content_that_would_break_the_game` and `save::numbers_out_of_range_load_in_range` fail only in the whole-workspace run (pass alone and in sim-core runs): find the shared state. Clippy: `ll-tools` unused dependency `client-logic`.~~ (U-07M: serde_json's `float_roundtrip`, unified into sim-core by a workspace build; the tests hold under both parses, three full M1 runs clean for them; `client-logic` only with `ll-tools`' `game`.)

## After U-07M (2026-12-01, branch p4/small-fixes; render-plan/notes/U-07M.md)
- Open on the base already: `create.mjs --client rs` stops at step 4's "Look at …" click (`.offer .card[data-home] .pick` never visible to Playwright, both thread modes, also on 8aa3eefc2); `client-ui`'s `a_narrow_canvas_stacks_the_head_the_world_and_the_panel` fails (alone too).
- ~~Awake/asleep rooms (`findDarkRooms`) still empty on RS, `Lamps::set_dimmed` not called: a windowless room's lamps are not lit by day while someone is awake in it (R-07).~~ (U-07N: ported; `rs-dark-room.mjs` pairs, the bedroom awake by day 15.4 → 4.2 mean, asleep at night 15.0 → 2.0. Left: `Street::set_up`, the neighbours' windows by who is up, still not called.)


## After U-07K (accepted, branch `p4/move-town`; render-plan/notes/U-07K.md)
- Done: step 2's "Move the town" as the TS's (its box's ghost over the land, Escape, the question first: "Moving the
  town lays out the streets again: your streets and zones go.", "Keep my layout"; the site laid out again, kept for its
  land); the same question now before Propose again and a change of town or villages (the RS threw edits away
  unasked). `create.mjs --layout …,move` (opt-in): TS, RS worker and main thread clean, the same move (271, 351 →
  50, 185; 61 roads); laid out again in 3.5–3.8 s (TS 6.1 s).
- Done: the narrow layouts left (U-07I's open points): every step stacks at ≤ 760 px (steps 4–5: step 4's world over
  its cards, 1.8 shares to the choices' 1), step 1's nine places in a row, the figures hidden at ≤ 1120 px, step 4's
  cards column `clamp(280px, 46%, 420px)` at ≤ 1000 px.
- Pairs (mean / % over 8): step 2 5.76 / 12.6 (1920 × 1080), 7.31 / 17.6 (740 × 1000); the move's shots 6.1–7.0 /
  14–16 and 7.5–9.4 / 18–24; step 4 12.7 / 30.7 and 16.4 / 33.7; step 5 26.8 / 31 and 29.6 / 42 (step 5's panel, not
  the frame). Not inside the line: the stage's renderer, step 5 as the TS's.
- Sizes: client.wasm 7,271,148 B gzip (+24.6 KB); client-shell 83,834 B (unchanged).

## After p4-abc (2026-12-01: U-07K accepted, U-07L partial, U-07M accepted; all merged, 8b350420b)
- Stage pairs still over the line after U-07L (step 1 4.5, step 2 5.5, step 3 9.9, editor 7.5–8.3 mean; step 4 12.7, step 5 26.8): step 3's towns name lots differently (worldgen), ~~grass gusts at each client's wind time (tool needs a held clock)~~ (U-07N: held with `--wind`, 0.03–0.3 of each step's mean, 0.2–2 points of its share over 8), land +1.4–2 of 255 lighter (cause not found), text kit glyphs, step 5's panel (not yet the TS's).
- ~~Windowless rooms: awake/asleep room sets empty on RS and `Lamps::set_dimmed` never called, so a windowless room stays dim by day with someone awake in it (R-07).~~ (U-07N.)
- a21d11669 (p4/stage-look) committed 1,492 files of crates/target, removed again in 862a3cbf3 but still in history: rewrite before pushing. `/crates/target` now ignored.
- create.mjs step 4's "Look at …" click on RS: fixed by U-07K (cards scrolled by the wheel); `a_narrow_canvas_stacks…` passes again.
- Workspace nextest on the M1: 7 voice tests need `web/public/voice` in the M1 copy (not a code fault).

## After U-07J (2026-12-01, partial, merged)
- Edited town shown, release medians (worker / main vs TS): remove a lot 1.20 / 1.18 vs 1.11 s, swap a park 1.03 vs 0.68 s, move a lot 1.52 vs 1.34 s, remove a street 2.03 vs 2.48 s (RS faster), build-up 1.73–2.05 vs 1.85 s. Was 2.5–3.1 s (move a lot 6.7 s).
- Left: the sim's new game in wasm (~0.5 s), `Ground::relay` in one frame (0.13–0.45 s), the street's static parts replanned in full on any road change, ~0.2 s of chunk streaming after.
- 3 of 6 final-round sessions measured the old numbers (2.6–2.9 s, move 6.7–7.4 s) while another agent ran beside it; seven later ones never did; cause not found: re-time on a quiet machine (T-06).
- sim-core `World::new` 1,128 → 410 ms, save read 1,071 → 432 ms native (bit-exact).
- Release (no-bench) client.wasm size not measured after this merge (bench 8.09 MB gzip): run ci-wasm-size.sh.

## After U-07N (2026-12-01, accepted, merged)
- Build-again close-up fixed (tool: a tag came up under the pointer and took the wheel); 10/10 clean.
- Windowless rooms lit as the TS's (`rooms_seen`, `set_dimmed`): bedroom awake by day 4.23 / 10.8 %, asleep at night 1.98 / 3.5 %.
- `?wind=<s>` holds the wind clock (bench/dev only): the gusts are at most 0.3 of each step's mean, so not the gap. Left in the stage pairs: ~~the land 1.4–2 of 255 lighter~~ (U-07O: the dev TS's source textures, mips averaged in gamma space; against the TS production build the land is within 0.5 of 255 a channel, step 1's land 1.82 / 1.68 %: judge the stage pairs against it, `create.mjs --url <its vite preview>`), the panel's text, step 3's other places.
- Open: ~~`Street::set_up` never called on RS (neighbours' windows don't light by who is up at night)~~ (U-07O: ported, kept by house; `rs-light.mjs --poses street` 22:00 1.92 → 1.75 mean); ~~RS drops the stage hover when the pointer moves onto the hovered lot's tag (TS keeps it)~~ (U-07O: kept as the TS's, `rs-tag-hover.mjs` 2/8 → 6–8/8; the hovered tag's own look not built).
- Release sizes on bccacd80a: client 7.29 MB gzip / 20.9 raw; simworker 4,394,511 raw of its 4,430,000 budget (99 %): the next sim-core growth breaks CI.

## After U-07P (accepted, branch `p4/range-ghost`; render-plan/notes/U-07P.md)
- Done: the range's (and a peak's) ghost in Shape the land: drawn on the canvas as bands in the land view's overlay (the TS's 1.4 px white line over its drop shadow), in the page as `svg.ghost path` (mirror kind `PATH`: a div's inner `<svg class=ghost>`). `land.mjs --client rs` 3 faults in both thread modes (the R-13 street ones).
- Sizes: client-shell 84,136 B gzip (+302 B; baseline moved), client 7,289,656 B gzip.
- Open: the lines are softer than the TS's (drawn before the render scale and post chain, not over them at full resolution); the game's Land tab has no ghost on RS (TS: `LandTools.svelte`); `rs-creator.mjs --thread main` stopped twice in four runs at `.cards .card.selected` not visible (not this change's screen).

## After U-07O (2026-12-01, branch p4/small-4; render-plan/notes/U-07O.md)
- Neighbours' windows lit by who is up at night (`Street::set_up` ported, kept by house); the stage keeps a lot hovered while the pointer is on its tag.
- The land's +1.4 R / +2.0 G was the TS reference's (dev server: source textures, GPU mips in gamma space): against the TS production build the RS land is within 0.5 a channel. Take stage and game pairs against a production bench build (`create.mjs --url`, `rs-light.mjs --prod`); `?wind=` now held in TS bench builds too (needs a new bench build to use).
- Open: the hovered tag's own look (`.tag.hover`); RS streams fewer homes than the TS at the street camera (one house's windows by the far LOD); create.mjs's step 3 close-ups need the dev server; render.mjs `--client rs --shots` timed out here (not looked into).

## After p4-small-4 (2026-12-01: U-07O accepted, U-07P accepted; merged 46cb9ba8b)
- Land +1.4–2 lighter was the pair tools comparing against the TS dev server (source textures, mips averaged in gamma); against the TS production build the RS land is within 0.3–0.5 of 255. Stage and game pairs should be taken against a TS production build (`create.mjs --url`), with a fresh TS bench build so `?wind=` holds there too.
- land.mjs --client rs: 3 faults left, all R-13 (street on the landscape's surface). [x] (U-08A) The range ghost lines are softer than the TS's (drawn before the render scale/post chain; a screen-space line pipeline would match). [x] (U-08A) The game's Land tab has no ghost on RS (`GameState::land_ghost` never set).
- Shell 84,136 B gzip (+302 B for the `Path` mirror kind; baseline moved).
- Open: ~~the hovered tag's own look (`.tag.hover`)~~ (U-07Q); [x] (U-08B: 101 homes / 30 chunks on both now) RS streams fewer homes at the street camera (93–101 vs 111–116); garden-at-night pose not paired (`render.mjs --client rs --shots` timed out); rs-creator `--thread main` flaky (2 of 4 stopped at `.cards .card.selected` not visible).

## After U-07Q (partial, branch `p4/step5`; render-plan/notes/U-07Q.md)
- Done: step 5 as `ChooseHome` (who moves with bonds and chips, Start with, Garden, the card with rates and price parts, Closest neighbours, the list closed under its header beside the world and first when narrow, the area chips, Within savings / All for sale, the legend, the figures, "Not enough beds"); the stage tags only the home chosen, their home now and the lot hovered (`.tag.hover`), in today's tag look; the lot highlights (R-18: ring, glow, curtain, far wash) on steps 4 and 5; step 4's cards, titles, figures and options as the TS's; `Style::spacing` (letter spacing) in the text kit.
- Pairs against the TS production build: step 5 5.2 / 8.6 % (was 26.8 / 31), 740 × 1000 9.2 / 17.3 (was 29.6 / 42); step 4 9.2 / 14.2 (was 12.7 / 30.7), 740 × 1000 13.2 / 24.1 (was 16.4 / 33.7). Not inside the line: the stage's town (places from the generator, front paths, impostors, tag choice), the kit's glyphs, the portraits.
- Open: an empty lot and a garden size not shown on the stage (the TS shows the town again); highlights snap (no 0.12 s ease, no beat); ~~the selected tag not scaled 1.06~~ (U-08E); the kit rounds explicit line heights up (lists drift 1 px a row).

## After U-07Q (2026-12-02, partial, merged 659687a2e)
- Step 5 built as the TS's (panel, chips, home card, neighbours, list, area chips, Within savings, tags only chosen/home/hovered, `.tag.hover`, lot highlights on steps 4–5). Pairs vs TS production: step 5 5.2 / 8.6 % (740: 9.2 / 17.3), step 4 9.2 / 14.2 % (740: 13.2 / 24.1): the stage's town (generator's buildings, front paths, impostors, tagged lots), text glyphs, list rows 1 px taller, portraits, step 4 cards 2–4 px higher.
- Open: "An empty lot" / another garden size do not redraw the stage's town; highlights snap instead of fading 0.12 s; the chosen lot's ring does not pulse.
- Step 5 main-thread work per frame: RS 1.7 / 3.1 / 4.6 ms (idle / stage / list) vs TS production 18.1 / 12.8 / 5.2.
- client.wasm 7,334,399 B gzip (+44.7 KB).

## After U-07R (accepted, branch `p4/step5-rest`; render-plan/notes/U-07R.md)
- Done (the "Open" line of U-07Q): [x] "An empty lot" / another garden size redraw the chosen lot on the stage in place (the lot laid alone, spliced into the simulation's town, taken on by `relay_town`; the camera kept): RS 0.62–0.81 s against the TS's 0.70–1.39 s; [x] the highlights fade over 0.12 s (only the fading lots written each frame); [x] the chosen lot's ring beats (in the shader, by the wind's clock).
- Step 5's cost unchanged: RS main 1.65 / 3.14 / 4.65 ms (U-07Q 1.7 / 3.1 / 4.6). client.wasm 7,344,005 B gzip (+9.6 KB); client-shell unchanged.
- Open: the camera on a home chosen in step 5 is not the TS's shot (the lot pairs 34–37 / 64–66 % for it and the panel's scroll); no car parked in a spliced lot's drive; `rs-creator.mjs` worker flaky at Creation's card (1 of 3).

## After U-07R (2026-12-02, accepted, merged)
- Empty lot / garden size redraws only that lot in place: RS 0.62–0.81 s vs TS production 0.70–1.39 s. Highlights fade (0.12 s), the chosen ring beats.
- [x] (U-07S) Step 5 pairs with a home chosen read 34–37 mean / 64–66 %: the RS camera on a chosen home stands elsewhere, and the TS panel stays scrolled to the list. Match the camera and the scroll (then re-pair; also at 740×1000).
- [x] (U-08B) A changed lot that is the lot in view falls back to a whole rebuild (seconds). [x] (U-07S) No car parked in a spliced lot's drive (TS shows one).
- [x] (U-07S) rs-creator in the worker: 1 of 3 runs stopped at Creation's selected card "not visible" (also seen by U-07Q and U-07P): flaky, find out.
- Gates stayed on an emptied lot in kept-in-place towns: fixed (render/street.rs).

## After U-07S (accepted, branch `p4/small-5`; render-plan/notes/U-07S.md)
- [x] The camera on a chosen home: the menus' rig had no ground, so a close shot's target was not lifted onto the land as the TS's (`showTown` gives its rig `heightAt`); now lent the land's heights each frame. The panel's scroll was the tool's (Playwright scrolls the TS's on a click): `create.mjs` chooses the row by the keys and wheels radios into the panel's middle on both clients. Lot pairs 1920: 10.3–11.3 mean / 20.6–21.8 % (were 34–37 / 64–66), 740: 10.2–11.2 / 21.5–22.0.
- [x] `rs-creator.mjs`'s card: the tool's (a random household's selected card below the pane's fold has no mirror size); cards wheeled into the pane: 6/6 worker, 6/6 main.
- [x] The chosen empty house is laid as the player's (their car in its drive); a spliced lot's cars stand apart from the simulation's rows (`CarPoses::stand`); the menus' town draws its cars round its rig's target.
- Open: the TS's stage draws the chosen lot without drive or front path (the RS's the simulation's: the largest share of the lot pairs left); a lived-in chosen home keeps the simulation's car (the TS's parks the player's there always); the ring's corners brighter on the RS. client.wasm 7,345,412 B gzip (+1.4 KB), client-shell unchanged.

## After U-07S (2026-12-02, accepted, merged 4821b8519)
- Chosen-home camera fixed (the rig now stands on the land's heights, as the TS's); panel scroll and rs-creator flake were the tools (rs-creator 6/6 both modes now). Spliced lots park the player's car.
- Step 5 pairs with a home chosen 10.3–11.3 mean / 21–22 % (was 34–37): the TS stage draws the chosen lot without a drive or front path, the RS draws the simulation's. Choose which is right.
- Open: [x] (U-08B) a chosen home where a household lives keeps the sim's car (TS: the player's always parked); ~~the selection ring's corners brighter on RS~~ (U-08C: the TS's one scaled mesh).
- The M1 was unreachable (ssh and ping time out) for the whole run; everything built on this Mac.

## After U-07U (accepted, branch `p4/r13-surface`; render-plan/notes/U-07U.md)
- Done: R-13's shared surface in the game: the landscape's `BuiltSurface` handed to the street (a clone, `Street::land_moved`) when a lot's ground is attached and after every stroke, undo or redo (`landUnderTown`); `__streetBridges`/`__streetGap`/`__groundDrawn` read it as the TS's. `land.mjs --client rs` **clean in both thread modes** (was 3 faults); the raised road drawn on the raised land (it was buried). The camera's `Folk` reads the land (`groundY`, `targetGround`, the eye kept over the land).
- The camera after Move in: the TS's −2.84 m (FIX-P4-A) is a transient before its datum is taken on; 3 s later it stands at −0.0006, where the RS stands from the start (0).
- Game poses (village, bigworld; orbit, play, garden-night, down-day, 783 m, wide) identical before/after; town view draws 876 vs 892, GPU in the noise (another agent's browser ran the whole time).
- client.wasm 7,350,869 B gzip (+5.5 KB; the CI baseline moved: it was 2 % behind since U-07Q); client-shell unchanged.
- Open: [x] (U-08A) the datum not following the home's pad after a stroke under it (the house keeps its height until built again); [x] (U-08A) the home's floors, porch and farm rows not drawn after a raise across the road (base too, not looked into); [x] (U-08A) the settler and the landscape still solve the surface twice a stroke (the street takes the landscape's).

## After p4-step3-r13 (2026-12-02: U-07T accepted, U-07U accepted; merged 8304ca10b)
- Step 3 now faster than the TS: `--code` world RS 5.4–5.5 s median vs TS production 6.7 s; city world 5.7 vs 7.7 s (was 7.7 vs 5.8). Open: [x] (U-08B) ktx2 maps decoded again per LotView (~0.45 s dev); ~0.7 s idle while the sim builds its World (U-08B: still open).
- R-13: land.mjs --client rs ends with no faults, both thread modes; street and land on one surface; play camera on the landscape's ground (the TS's −2.84 m was a moment before its ease, both end at the ground).
- Open: [x] (U-08A) after a stroke under the home the house keeps its height until rebuilt (TS `applyDatum`); [x] (U-08A) after a raise across the road the home's floors, porch and the farm's rows stop drawing (base too); `__camera` poses in game overridden by the glide back home.
- Town view 783 m Medium GPU 11.05 vs base 10.38 ms (draws 876 vs 892) measured beside another agent: re-time quietly.
- Release sizes on 8304ca10b: client 7,437,093 B gzip / 21.67 MB raw (ci-wasm-size passes); shell 84,136.
- Next: the P4 re-check (check:P4c), pictures against a TS production build.

## After U-08D (partial, branch `port/render-speed`; render-plan/notes/U-08D.md)
- Done: no residents in the menus' town (town-day p99 361 → 31 ms); the house in view whole from the town view (overview pair 3.23 / 8.80 → 3.17 / 8.63 %, 783 m draws 865 → 770); gate swings; parked rides drawn by the lot (hidden while ridden, left out where a place leaves them); native GPU tests run (all pass).
- Not met: 783 m draws 770 against 250 (draw commands cost almost no GPU; the TS draws 1,339); Medium GPU budget (unchanged, lawn/plants/MSAA/contact shading: a look decision); overview still outside the line (the TS's paving fault).
- Open: 783 m frame p99 148–315 ms (TS 46) in the game's lot view with residents; parked rides' far version and paint; the gate's hand and sound.

## After U-08C (partial, branch `port/pictures`; render-plan/notes/U-08C.md)
- Done: the stage's town is the same town (drafts bit-identical); the tags now pick the TS's lots (not held) with its edge look; text line heights at 1/64 px, panel borders, step 4's cards (Play at the foot, badge cut first, skin-tinted faces); quilt; ring; portraits after the sky; studio residents see the stage camera.
- Pairs vs TS production: step 3 4.37 / 7.2 % (was 6.67 / 10.7), step 4 4.42 / 7.3 (8.30 / 13.3), step 5 3.91 / 6.3 (4.91 / 7.6), step 5 with a home 6.2–7.1 / 13–14 (9.6–10.9 / 20–21). Dev pages poses, poses-close, previews, catalogue inside the line.
- Open: step 3's motorway cut short at the haze edge; a held clock for the creator stage pages (idle glance phase), then its collar; cosmic-text glyphs vs Chrome's; RS scroll thumbs at rest.

## Owner decision (2026-12-02 21:05)
- Medium GPU budget: keep the TS's look (lawn, plants, MSAA, contact shading) at 3.0–4.0 ms rather than cut it to the 2.4–2.6 ms budget (TS 4.6–6.0 ms). The budget miss is accepted, not a P4/T-06 fault.
- Also taken on the main session's recommendation: step 5's chosen lot keeps its drive and front path; the TS menus' paving under the land is not copied.

## After U-08A (branch `port/land-game`; render-plan/notes/U-08A.md)
- Done: the world follows the home's pad after a stroke, undo or redo (`LotView::datum_moved`, the TS's `applyDatum`); that was also why the home's floors, porch and farm rows vanished after a raise across the road (the new pad's slab covered them). `land.mjs` checks the pad (0 m off after both built strokes).
- Done: the range/peak ghost drawn by the interface (`Paint::Ghost`, UI kind 8) at the device's pixels, crisp as the TS's; shown in the game's Land tab too (`land.mjs` drags a range in play).
- Done: a settled stroke's surface solved once (the settler's handed to the ground): stroke end 58.9 vs 70.3 ms.
- client 7,443,307 B gzip (+6.2 KB); shell 84,136 (unchanged).
- Open: RS built-land strokes move less than the TS's (0.44 vs 0.61 m, 1.7 vs 2.4 m); one farm field drawn as grass (TS plowed rows); the settler made on the surveyed world (stale once the town is laid with other lots or roads); grass not regrounded after strokes; land.mjs TS/RS shots not pose-matched for pairs.

## After U-08E (accepted, branch `port/leftovers`; render-plan/notes/U-08E.md)
- [x] rs-setup's Build again lap: the tool (step 3's making panel still in the mirror, a box's removal told at 10 Hz); 4.6 / 5.1 s medians (worker / main).
- [x] "Beside streets only" an `<input type="checkbox">` (mirror kind `CHECK`; client-shell 84,331 B gzip, +195 B, baseline moved); `create.mjs` uses the TS's selector on both clients.
- [x] The lot in view's things renumbered as the new game after an in-place update.
- [x] `newgame.json` in one form (the TS's `{ root, blobs }`): either client opens the other's step reports; `shown` and `site` filled; a gentle plane's `box` named as the TS's. `rs-reports.mjs` 40/40 in both thread modes.
- [x] RUST-PLAN 1.4: already right (60cdc7d0b).
- [x] Bench tools on /rs/: room/check serve `?opt=`, profile and keep take `--client rs`, memory-ab runs; the TS-internal tools listed (notes).
- [x] The selected tag `scale(1.06)`.
- Open: rs-kit's "A map" image has no name or height in the mirror; `land.mjs --client rs` on a world of the day's dice: "woods changed nothing" (clean with `--code`).

## After U-08B (partial, branch `port/stage-stream`; render-plan/notes/U-08B.md)
- [x] A lived-in chosen home parks the player's car (as `ChooseHome`). [x] A changed lot in view is taken on in place, handed to the street (no whole rebuild). [x] The game ranks the stream by the camera's chunks (`reprioritize`, as `onWatch`). [x] ktx2 maps decoded once a thread. [x] Street camera: 101 homes / 30 chunks on both clients (no change needed).
- Edit session "town shown" (release, 3 rounds, median, TS dev / RS worker / RS main): remove a lot 1104 / 1550 / 1183, swap a park 626 / 1250 / 1050, remove a street 2648 / 2050 / 1933; the rest within 0–230 ms of the TS. Regrouped windows now drawn at once, edited towns' chunks in covered slices (remove a street was 4050 dev).
- Open: the sim's World after the restart (~0.7 s) is the edit's cost; overlap it with the editor's preview (`EditedTown.preview`), or cheapen the sim's new game. `Ground::relay` and the street's static parts still replanned whole. `land.mjs` "woods changed nothing" from the base (U-08C too).
- Checks clean (rs-fit 46/46 both modes). client.wasm 6,550,200 B gzip on the M1's release build; shell unchanged.

## After port-finish stage 1 (2026-12-02 21:25; U-08A accepted, U-08B partial, U-08C partial, U-08D partial, U-08E accepted; merged e90dd9fe7)
- The owner meant to run the P4 re-check; the workflow was stopped when its own check:P4c started (nothing of the check ran). T-06 waits for the owner.
- Still open from these packages: edited town on small edits slower than the TS (swap a park 1.05–1.25 s vs 0.63; remove a lot worker 1.55 vs 1.10): the sim's World build after the restart (~0.7 s) not overlapped; `Ground::relay` and the street's static parts still replanned whole. 783 m 770 draws (plan 250; TS 1,339). Medium GPU budget: accepted by the owner. Stage pairs over the line (steps 3–5 3.9–5.6 mean, chosen 6–7, creator 3.7–4.0): pixel noise, kept drive/path, motorway at the haze edge, scroll thumbs, glyphs. land.mjs "woods changed nothing" fault seen by U-08C (U-08A's later run had none: re-check).
- Shell 84,331 B gzip (+195 B for the checkbox mirror kind).

## After U-08F (partial, branch `port/p4-fix`; render-plan/notes/U-08F.md)
- [x] (1) Editor speed: step 2's one-way and avenue take on the land drawn before (tiles' shading, grass and lawn made again only where they may differ), the lawn's noise kept, pads' edges by cell. Town shown, RS worker / main / TS dev: one-way 700 / 683 / 822, avenue 783 / 750 / 1081 ms. [ ] Swap a park still 933 / 933 against 695 (the sim World after the restart).
- [x] (2) Back in step 2: the RS was wrong (a name field gave its name to another street, and gave an old name back when left after Enter); now 60 roads / 3 edits as the TS's layout. The TS's "61 / 0" is its step 2 not attached again (its layout holds 60 / 3).
- [x] (3) Throughput fps / p99: not changed (the bench's one frame in flight, FIX-P2-A; vsync numbers ahead of the TS). Game, not P4.
- [x] (4) The viewed lot's garden paths and the town's paving on it drawn (the creator's flat's lot was lawn).
- [x] (5), (6) Documented (not faults; tool limits unchanged). The creator stage's held clock not built.
- Open: step 3's small edits still a little slower than the TS dev server (the sim's World after the restart not overlapped; `Ground::relay` and the street's static parts replanned whole).

## After port-finish (2026-12-03 08:20; check:P4c not met → U-08F → check:P4d not met; T-06 not started)
- P4 is met everywhere but editor speed (render-plan/p4-check.md, check:P4d; bench-results/rs-P4d/compare.md). Every New game step, Creation, menus and Continue are faster than the TS production build (page to game 19.9 / 21.0 s vs 33.8; Move in 3.7 vs 11.4 s); GPU lower at every pose (783 m Medium 8.5 vs 10.7 ms); nextest 3,747/3,747, clippy clean, rs-fit 46/46, sizes pass (client 7,477,366 B gzip).
- Holding P4 back, against the TS dev server (the edit session cannot drive the TS production build): swap a park town shown 0.90–0.93 vs 0.67–0.69 s, built again 1.42–1.50 vs 1.31–1.32; undo/clear town shown +0.04–0.11 s; main-thread build-up/clear built again +0.02–0.08 s. 9 of 14 edits faster. Cause: the sim's World rebuilt after the restart (~0.3 s), not overlapped with `Ground::relay`; the street's static parts replanned whole.
- Owner's choice next (nothing started): (a) one more Opus fix agent for those edits (overlap the World build with the relay, relay/replan only the changed part) then a short editor-only re-check, about 3–5 h; or (b) accept the remaining 0.02–0.25 s as within P4 and start T-06 (about 3–4 h), which ends with the table to sign before X-01.
- Open, not P4: worker throughput fps at 783 m below the TS (98/96 vs 107/103, bench's one frame in flight, FIX-P2-A) while vsync numbers are ahead; main-thread throughput p99 131–198 ms; the creator's flat ground floor (TS bare slab, RS wooden floor + cabinet: which is right not settled); RS reads fetched bodies without checking the status (panic at characters/data.rs:419 on a missing file, seen through a stale TS build's rs/ folder); rs-home on the TS production build timed out once on "Snug"; the creator stage's held clock.
- The M1 refused ssh (port 22) from about 01:00 on; both checks ran everything on this Mac.

## After U-08G (partial, branch `port/p4-edit`; render-plan/notes/U-08G.md; check:P4e in render-plan/p4-check.md)
- [x] Step 3's edits: the restarted game starts viewing its lot (one world, not two), the street relaid first with its chunks streaming meanwhile, the settled town asked for in the frame it settled, the land's measures kept over a relayout of the same land. Town shown −0.03 to −0.40 s on every edit; 10 of 14 faster than the TS dev server.
- [ ] Swap a park 0.83–0.85 s against the TS's 0.69 (built again 1.33 / 1.43 against 1.32); undo, clear, remove a lot +0.05–0.11 s town shown. Owner's choice: (a) relay the stage from the settled draft while the sim's `World::new` runs behind it (the TS's way; a larger change, about a day), or (b) accept these as within P4 and start T-06.

## After T-06 (2026-12-03, branch `p5/review`; render-plan/parity.md)
- [x] Every picture set paired TS (production bench build; dev server for the dev pages, edit session, creator, `ts-fit`, `land.mjs`) against RS (release bench build), each pair looked at; section 7's table taken: Medium, High and Low, both thread modes, three rounds, median and range; every 3.1 knob read and Low run; sizes pass (client 7.48 MB gzip); fmt, workspace clippy `-D warnings` and nextest 3,747/3,747 clean.
- [x] Four faults of a few lines fixed: things' idle clips and minute clocks within the preset's ambient range (98118be8a); traffic lights' night lenses (d5de40a78); Camera sensitivity applied (11ce59d10); walk mode no longer draws the walker (f3e7ce7bf).
- [ ] Open faults (parity.md section 4, F1–F17): Build grid over the floors (F1), Low hedges and lawn patch (F2), neighbouring buildings not clickable (F3), door sounds (F4), food not pickable (F5), birds' ridges (F6), glyphs (F7), kit hint/Redo icon (F8), creator pane spacing (F9), Reduce motion and wind (F10), build-mode pop/boxes (F11), mirror view planes (F12), whole cars (F13), dev pages (F14), still view draws in `render.mjs` (F15), draw counts over target (F16), Low CPU and worker CPU p99 (F17).
- What the owner signs: the before/after table (parity.md 1a), the accepted list A1–A11 (A1–A5 owner decisions already taken, A6–A11 tool limits), and which F rows must be fixed before X-01 and which go to later packages. Targets not met by RS: draws (691 / 1,348 against 160 / 220), Medium orbit GPU avg 4.2–4.4 (A1), Low CPU 1.3 / GPU 4.2–4.6 at vsync, worker throughput 1.29× (main 1.95×), worker CPU p99, still view draws, 783 m worker 10.5 ms (main 8.8 ms, p99 157 ms).
- Not run: Safari, Firefox, hard reload outside Chromium (no driver here); the M1 (ssh refused all day: every number is this Mac's, the cold Pages build too); cold pipeline warm-up with a cleared GPU cache; ML rows.
- Next: X-01 on the owner's go.

## After the T-06 fix round (2026-12-04 01:20; U-09A done, U-09B partial, U-09C partial; merged 8675d1f93, ce88dd4cf, 537a5a518)
- Fixed: F1–F13 (all behaviour and look faults but the dev pages), F15 (the bench forced the frames; the client sleeps when still). Main thread: at most 4 frames in flight (p99 159 → 22 ms, no long tasks; no-vsync 783 m High 8.9 → 10.4 ms a frame).
- Open: F14 dev pages (text in dev scenes, close-up framing), F16 draws, F17 Low CPU / worker CPU p99, F18 783 m High throughput ≤ 9 ms (GPU alone 8.9 ms: needs less GPU work, not pacing).
- Combined tree: fmt and clippy clean, nextest 3,753/3,753; client 7,505,371 B gzip (baseline moved, +2.1 %).
- Next: the owner signs render-plan/parity.md; X-01 on the owner's go.

## After the open-points round (2026-12-04; U-10A–F merged, last e5e3a1da4)
- Fixed: F14 dev pages (35/37 in), F19–F22 (fetch parse, creator closed parts, two tool flakes), dove ridge with walls up, cloud/water clocks under Reduce motion, land L1–L5 (stroke time, grass regrounded, settler follows the town, posed land.mjs), worker CPU p99 (sound world diffed, lazy stream ranks): Medium worker p99 6.1 → 2.9 ms.
- Partly: F16 draws (783 m 778 → 372, town-day 1,241 → 420; GPU unchanged; targets need cluster pulling), F17 Low CPU 1.29 → 1.04 ms (target 1.0; per-resident poses, street streaming units).
- Owner decision pending: F18 783 m ≤ 9 ms needs fewer triangles (far versions by eye distance past 400 m: −0.7 ms, picture changes slightly) or stays open with the look kept.
- Open: L6 step 2–3 camera (one rig like the TS's menuScene), L7 step 1 mound 4.76–4.9 vs 4.92 m, clips page buttons not pressable, room lights under closed parts' lid; render.mjs `--extra diag=` ignored (use `--diags`).
- Combined tree: fmt, clippy clean; nextest 3,761/3,761; rs-fit 46/46 both modes; client 7,535,196 B gzip (+0.4 % on the baseline).
- Next: the owner signs render-plan/parity.md; X-01 on the owner's go.

## Owner decision (2026-12-04)
- F18 (783 m High throughput ≤ 9 ms): keep the look; no far versions by eye distance. Accepted open.
- The T-06 before/after table and accepted list in render-plan/parity.md: signed off by the owner ("fine").
- The small faults are to be fixed (4 agents, U-11A–D), then one last review round. The owner now asks to fix the pictures over the line too (step 5's drive and front path, scroll bars, letter shapes, the creator stage's household, the town view's paving): match the TS.

## After the last review round (U-12, 2026-12-04)
Verdict: not ready for X-01. Full report: render-plan/notes/U-12.md.
- Blocks X-01 (fixed U-13 2448be63a): labels cut with "…" (U-11D regression); likely `paint/mod.rs:529` `width + 0.5` → `+ 1.0`, then re-shoot steps 1 and 5.
- Should fix (all fixed U-13, render-plan/notes/U-13.md): Back from step 3 keeps step 2's old camera (~20 lines + test); `movers.rs:819` wheel slice panic; world code field without a length limit; land tab `held` not cleared; door sounds pile up; ghost template rebuilt per pointer move.
- Nits and unneeded code: listed in U-12.md.
- Proposed: one Opus agent fixes the blocker and the six should-fix points, then rs-fit both modes + steps 1/5 pairs. Then X-01 on the owner's go.

## Owner decision (2026-12-05): Chromium and Firefox only
- Safari/WebKit dropped: WebKit's WebGPU hung the Mac's GPU three times in U-15 (WindowServer watchdog). Firefox kept (passed everything in browsers.md).
- The shell refuses every browser but Chromium and Firefox before any GPU device (`crates/client/shell/src/boot.rs` `supported`): "This browser is not supported. Please play in Chrome, Edge, Brave or Firefox."
- The WebKit-only draw path (a91c4e16b) is reverted; the general fixes stay (devicePixelContentBoxSize fallback, depth rows' empty fs, character set loaded once a thread c69639c2b).
- X-01: README/Credits name Chrome, Edge, Brave, Firefox (README still says Safari + WebGL2 fallback: the TS's line).
