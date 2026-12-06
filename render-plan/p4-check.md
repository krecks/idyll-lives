# P4 check: is "new game" met?

Milestone P4 (RUST-PLAN.md 8.1): "Menus, the five New game steps, editor, creator, previews; world pins reproduced."
Checked 2026-11-30 on `feat/render-rs` 3e02ab8ba (G-14 and U-07 merged), with this check's fixes on top
(7e3d8f502..173e328ef). M3 Pro, Chromium headless on the real GPU, the release bench build (built on the M1). Rows,
times, sizes and every pair: `bench-results/rs-p4/compare.md` (not in git; `run.sh` beside it).

P5 packages merged in this run (all seven, by `git log`): G-14 (4aad0d59e, P4's menus' scene and host), U-07
(3e02ab8ba, P4's setup screens), A-08 (e8bc12b01), T-03 (99802a4e6), T-05 (5b683cdf3), D-03 (0df0e21d4), A-07
(2b4635691).

## Verdict per area

| Area | Met? | How it was checked, what holds back | Owner of what is open |
|---|---|---|---|
| Menus | **Yes** | Main menu over the shipped still, New game, Continue (with its picture), Load game, Settings; after a new game the menu shows that town's picture ("Ashwood, Golden hour"). `rs-newgame.mjs` 12/12: game up 9.8 s, back 282 ms, Continue 718 ms (TS 2.4 s), New game again 8.5 s. No fly-in or veil drawn (no menus' town on screen; G-14 note 2) | R-18 / G-14 (fly-in, veil) |
| Five New game steps: the flow | **Yes** | `rs-setup.mjs` 24/24 in the worker and on the main thread; `create.mjs --client rs` runs every step with today's selectors (1 fault: no stage to bring the camera to); `loading.mjs --client rs --newgame` (new here) through all five to the game | - |
| Five steps: as the TS shows them | **No** | No 3D town stage behind steps 1–5 (the menu's backdrop instead): no land, layout map, built town, lot tags, highlighted home. Step 1 has no "Shape the land"; step 5 is the household staying in its home only (no homes for sale, money table, neighbours, "Not enough beds"). Look differences in the pairs: offer in one column (TS two), square faces, no "village" badge, eyebrows not upper-case, no place icons | U-07 follow-up over R-18 (town stage), G-13 |
| Editor (layout and town editor, cards, ghosts, land palette) | **No** | Not built (`screens/editor` is a stub). The TS pairs (street, one-way, lot and civic ghosts, zones) have no RS counterpart. `land.mjs` cannot run on RS (no `__land`, no brushes); on the TS it has no faults | U-07 follow-up (editor, cards, palette) over G-13/G-12; D-02 (`__land`, `__townEditor` hooks) |
| Creator | **No** | Not built: "Create your own" shown disabled ("not in this client yet"); `loading.mjs --create` runs on the TS only | U-07 follow-up (CreateHousehold) over R-20's creator stage |
| Previews | **Yes** | `rs-previews.mjs` (fixed here): 118 portraits in 683 ms (target ≤ 2.6 s), no step between frames over 16.7 ms; 8 item pictures; save picture JPEG. Faces on step 4's cards and step 5 drawn (70–75 per offer in 1.2–1.5 s, TS 1.5–1.8 s) | - |
| World pins | **Yes** | Rust: 22 `macro_` slow tests pass (all 35 classic worlds, 9 places + 2 cities, 11 land-first, 2 settled: equal to the TS's drafts). TS: `g07.ts` again on the M1, the 35 SHA-256 pins hold and every hash in `macro.json` is unchanged (timings only) | - |
| `rs-fit.mjs` | **Yes** | 46/46 worker, 46/46 main thread, before and after this check's fixes | - |
| Loading (boot, New game to first picture) | **Yes, faster** | Boot 452 ms (TS 1,317); Move in → game up 8.0 s (TS 12.3 s); page → game 17.0 s (TS 36.0 s). RS steps 1–3 make the world without a 3D build, so not like for like | - |
| World generation, small / medium / city | **Yes, faster** (not like for like) | RS land 0.7 s, layout 1.4–1.9 s, town 0.6 s at every size (on the making panel's 500 ms floor); TS 1.9–2.0 / 5.9–6.4 / 5.5–7.1 s with its 3D build. TS generator in Bun 2.2–4.3 s a world; native Rust 0.2–0.6 s. The wasm build alone is not read under the floor | - |
| Sizes | **Yes, shell at the edge** | `client.wasm` 6.44 MB gzip / 18.83 MB raw (≤ 10 / ≤ 30); `client-shell.wasm` 89,583 B gzip (≤ 90 KB: 417 B left after A-08's +7.2 KB). CI's size check failed against the old baseline; moved (7e3d8f502) | A-08 (any more shell growth breaks the budget) |

**P4 is not met.** Met: the menus, the five steps as a flow (step 1's land, step 2's proposal, step 3's town, step 4's
households with their faces, Move in to the game, Save and quit, Continue), previews, the world pins, and the times
and sizes. Not met: the town stage behind the steps, the editor (layout and town, ghosts, cards, land palette and
`land.mjs`), Creation, and step 5's homes for sale; all U-07's own open points.

## Fixed in the check (committed)

| Found | Fix | Commit |
|---|---|---|
| CI's wasm size check failed: the shell 8.7 % over its baseline (A-08's service worker, within budget) | Baseline moved with `ci-wasm-size.sh --update` | 7e3d8f502 |
| Step 2's figures and summary drew "≈" as a box (the shipped Inter cut has no glyph) | The shaper draws "≈" as "~"; the mirror keeps "≈"; test | 5b838340a |
| `create.mjs`'s street session failed on the TS (`liveStreet`/`verdictOf` take an options object since 1641a8a3d) | Calls updated | bb9e7c686 |
| `rs-previews.mjs` failed: the page opens on the menu now | It asks for the village lot (`bench=village`) | bb9e7c686 |
| `loading.mjs --client rs` could only Continue | `--newgame`: the five steps as the TS, residents read from `__osw.sims`; README row | bb9e7c686, 173e328ef |

## Still open, in order

1. **Town stage** for steps 1–5 (R-18's menus' town on the renderer, U-07): the world drawn as it is made, tags,
   highlights, the camera's shots; then fly-in and veil (G-14).
2. **Editor**: layout and town editor over G-13's state, its cards, ghosts, Problems list, land palette and brushes,
   `__land`/`__landDebug`/`__townEditor` (D-02), then `land.mjs` and `create.mjs`'s layout and edit sessions on RS.
3. **Creation** and step 5's homes for sale, moving to another home, "Not enough beds", toasts over the steps.
4. Look differences in the pairs (above); after Move in the RS camera opens with a neighbour's roof over half the home.
5. RS New game is not seeded from the page (`roll()` in the client worker): tools cannot make the same world twice.
6. `create.mjs` on the TS: the edit session's way back to step 2 and on again timed out (120 s) after a one-way edit
   left 3 homes unreachable; not looked into (tool or TS).
7. The shell is 417 B under its 90 KB budget.

## Re-check 2026-12-01: after U-07B, P2-FAR and FIX-SMALL

On `feat/render-rs` c3fafa87b; all three merged (U-07B 230cd038f, P2-FAR 9d7554cf5, FIX-SMALL 514241b64), and since the
first check also FIX-P4-A, D-02B, D-02C, A-05B, T-05B, SMALL-1, FIX-DEV, P2-GPU. M3 Pro, Chromium headless on the
real GPU, the release bench build (built on the M1); the TS's production bench build for `render.mjs` and
`rs-light.mjs` (built on the M1 too). Rows, times, sizes and every pair: `bench-results/rs-p4b/compare.md` (not in git;
`run.sh`, `m1.sh` beside it). The same world on both by `--code country-lrstm-j4r8ws` (FIX-P4-A).

**Two builds.** U-07C (39b8a5989) was merged into this tree at 03:11 while the check ran, and another session put its
bench build in `web/.rs` at 03:24. The RS runs up to then (fits, `rs-setup`, `rs-newgame`, the first `create.mjs`,
loading, generation, `steps`, the pages, the previews, `render.mjs` orbit-day/build/town-day) are of c3fafa87b's
build; those after (`render.mjs` 400 m and 783 m, the town and garden pictures, `rs-light`, the `create.mjs` re-runs
and the stage probes) of U-07C's. U-07C changes the New game screens' looks and `busy()` only; the verdicts below do
not depend on which. The sizes are c3fafa87b's release build (U-07C's notes give the same 6.74 MB).

| Area | Met? | What changed since the first check, what holds back |
|---|---|---|
| Menus | **Yes** | `rs-newgame.mjs` 12/12: game up 9.5 s, back 181 ms, Continue 214 ms, New game again 9.0 s |
| Five steps: the flow | **Yes** | `rs-setup.mjs` 27/27 in the worker and on the main thread (step 5's list, a home chosen, the game's home the chosen one). `create.mjs --client rs` every step, both thread modes, unchanged selectors; its step 3 close-ups were not close (fixed in the tool, below); after the fix one open fault at 2380 × 1546 (below) |
| Five steps: as the TS shows them | **No** | Steps 3–5 now have the 3D town with tags (U-07B), step 4 two columns with round faces and badges, the step 1 glyphs, the camera after Move in at the TS's angle (FIX-P4-A). Still: steps 1–2 without a stage (no land, no layout map), no "Shape the land"; step 5 is a list and a card, and tags every house for sale over the town at once (about 60), without the TS's chips, neighbours, rates, area chips |
| Editor | **No** | Not built (`screens/editor` 1 line). `land.mjs` cannot run on RS (no `__land`); TS no faults. `create.mjs`'s layout and edit sessions TS only |
| Creator | **No** | Not built ("Create your own" disabled). TS's `loading.mjs --create` runs |
| Previews | **Yes** | 118 portraits in 700 ms; previews pages 0.88 / 1.08 mean against the TS, the creator's stage 3.9–4.2 (FIX-SMALL: 7.1–8.0) |
| World pins | **Yes** | `macro_` 22 passed (M1); `g07.ts` (M1) the 35 SHA-256 pins hold, `macro.json`'s 58 hashes unchanged |
| `rs-fit.mjs` | **Yes** | 46/46 worker, 46/46 main thread |
| Loading | **Yes, faster** but step 3 | Page → game 23.4 s (TS 35.8), Move in → up 6.5 s (TS 12.4), Continue 0.74 s (TS 2.5). **Step 3 is now slower than the TS: 8.7 s against 5.9** (the stage's town built, U-07B; first check 0.6 s without it) |
| World generation, small / medium / city | **Yes, faster** but step 3 | RS land 0.73–0.74 s, layout 1.4–1.6 s (TS 1.9–2.0, 5.8–6.3 with their 3D builds); town 8.6 / 9.9 / 9.5 s against the TS's 5.5 / 5.8 / 6.9 |
| Pictures and frames | **Yes** | `render.mjs` RS faster at every pose (orbit-day 3.0 ms GPU against 4.7, 783 m 8.2–8.6 against 11.0–11.2, 858–880 draws against 1,334–1,364). `town-day` 3.5–3.6 mean against the TS (was 7.9); basement-22's pool gone; garden by night 0.6, outside-22 0.9 |
| Sizes | **Yes** | `client.wasm` 6.74 MB gzip / 19.6 MB raw (≤ 10 / ≤ 30); shell 84,001 B gzip (≤ 90 KB; CI's budget 120 KB since e9cc85395). CI's 2 % check failed on client.wasm (+2.9 % since acb05c2a9's baseline): baseline moved (f433fdb80) |

**P4 is still not met**: the editor (layout and town, ghosts, cards, land palette and brushes, `land.mjs`), Creation,
steps 1–2's stage and step 5 as the TS shows it. Everything else holds or is better than at the first check.

### Fixed in this re-check (committed)

| Found | Fix | Commit |
|---|---|---|
| CI's wasm size check failed: client.wasm 2.9 % over its baseline (P2-FAR, P2-GPU, D-02C, FIX-DEV; within budget) | Baseline moved to the release build's 6,738,041 / 19,619,200 | f433fdb80 |
| `create.mjs --client rs`: the step 3 close-ups were the overview (the wheel and the right drag started on a tag, which takes them, as on the TS) and the run still said "clean" | Each gesture starts at the nearest point with no tag; the close-up is a fault unless the camera came in to under half its distance, and the log says where the wheel was | 673900e08 |

### Still open, in order

1. **Editor** (U-07 follow-up over G-13/G-12, D-02's `__land`/`__townEditor`): then `land.mjs` and create.mjs's layout
   and edit sessions on RS.
2. **Creation** (`CreateHousehold`, R-20's creator stage).
3. **Steps 1–2's stage** (a land-only view), "Shape the land"; **step 5** as the TS's (chips, neighbours, rates, area
   chips, Within savings, not every house for sale tagged at once); step 1's code not monospace, flavour not italic
   (the upper-case heads came with U-07C).
4. **Step 3 takes 8.7–9.9 s on RS** against the TS's 5.5–6.9 (the stage's game: town file, simulation start, every
   lot dressed); and `rs-setup.mjs` books the Build again time under "cards" (`buildAgain` 25 ms; also in U-07C's
   notes, not found out).
5. `create.mjs --client rs` at 2380 × 1546: the second close-up (after Build again) failed in the one worker run and
   2 of 4 main-thread runs: the wheel at a point with no mirrored element under it left the camera at 1,203 m (the
   Rust tree took it, or nothing was hit; not found). At 1920 × 1080 and in `probe/wheel2.mjs` it works.
6. **`town-day` on RS: 11.7–11.9 ms GPU against P2-FAR's 8.8–8.9**, frame p99 250–265 ms, "residents ms" 26–42: look
   at P2-GPU's merge and the menus' town's residents.
7. The same `--code` gave the same households in loading.mjs, but another town at step 2 in create.mjs (TS "Mere
   Lake" ≈ 243 homes, RS "Still Lake" ~ 305): the town's dice still differ between the clients in that tool's path.
8. After Move in one bedroom's floor and bed differ (TS dark, RS light); the creator stage's beard seam. (The lake
   near black on step 3's first overview, c3fafa87b's build, is U-07C's late sky file, fixed there.)

## check:P4c (2026-12-02/03): after U-07T, U-07U and U-08A..E

On `feat/render-rs` 6360986af (U-07T, U-07U, U-08A..E merged), with this check's commits on top: 71dcd5934 (`cargo
fmt` over the client crates), 7a12d5eb3, b41c7af32, 0beac69cc (below). M3 Pro, Chromium headless on the real GPU, one
browser at a time on a quiet machine; RS the release bench build, TS a production bench build (`--assets prod`, built
on the M1) for every pair and time it can run (the dev server where a tool needs TS modules: the layout and edit
sessions, `land.mjs`'s game part, Creation, the dev pages). Both thread modes on RS. The M1 built and tested until
~01:00, then refused ssh: the last builds ran here by `m1-wasm.sh`'s own fallback. Rows, times, sizes and every pair:
`bench-results/rs-p4c/compare.md` (not in git; `m1.sh`, `run.sh`, `pair.py`, `render-table.py` beside it).

| Area | Met? | How it was checked, what holds back |
|---|---|---|
| Menus | **Yes** | `rs-newgame.mjs` 12/12 both modes (up 6.8 / 7.5 s, back 188 / 287 ms, Continue 725 / 801 ms); `loading.mjs --back` 3/3 both modes: Continue 0.74 / 0.76 s against the TS's 2.35; boot 0.35 / 0.48 s against 1.15 |
| Five steps: the flow | **Yes** | `rs-setup.mjs` 27/27 both modes; `create.mjs` steps 1–5 and step 5's lot clean both modes with the TS's selectors; `loading.mjs` through all five both modes |
| Five steps: as fast | **Yes** (after 7a12d5eb3) | Every step faster than the TS production build: land 1.44 / 1.66 s (TS 1.86), layout 3.57 / 3.96 (5.73), town 4.67 / 5.16 (5.79), portraits in view 0.26 / 0.31 (1.60, was 1.86 on RS), all 1.50 / 1.55 (1.75, was 2.27), step 5 0.30 / 0.56 (0.87), Move in 3.69 / 4.66 (10.94); Build again 4.1–4.6 s (8.4); small, medium and city likewise |
| Five steps: as the TS shows them | **Yes** (differences accepted or tools') | Against the TS production build, `--wind 12`: steps 1–3 3.1–5.9 mean, step 4 4.5–5.6 (740: 7.3), step 5 4.0–5.4 (740: 5.6). Left: scroll thumbs, glyph shapes and "≈", step 5's kept drive and path (owner), panes scrolled apart by Playwright |
| Editor (layout, town editor, cards, ghosts, land palette) | **No: as fast** | Works: layout session (zones, streets, Move the town), edit session (lots, build-up, streets, undo) and `land.mjs` (no faults) in both modes, the same three world faults as the TS. **Fixed: step 3's figures and tags stayed at the proposal's after every in-place edit** (b41c7af32). Slower than the TS's dev server in 4 of 14 edits (step 2's one-way and avenue 0.05–0.35 s, swap a park's town shown 0.16–0.19 s); faster in the rest (Move the town 3.4 s against 8.6). Back in step 2 after the session: TS 61 roads / 0 edits, RS 60 / 4 (not settled which is right) |
| Creator | **Yes** | `rs-creator.mjs` 21/21 RS checks both modes, 29 in all; open 0.20 s (TS 0.70), Move in 3.9 s (TS 12.1). Pairs against the TS dev server 7.8–11.4 mean (the town behind, sharper on RS) |
| Previews | **Yes** | 118 portraits in 0.70 / 0.67 s; previews 0.89 / 2.7 %, catalogue 1.06 / 3.2 %; creator stage 4.30 / 3.97 (the idle glance's phase, U-08C) |
| World pins | **Yes** | `macro_` 22 passed; `g07.ts` the 35 SHA-256 pins hold, `macro.json`'s 58 hashes unchanged |
| Tests, lint | **Yes** | nextest 3,744 / 3,744 (M1, voice files there), clippy 0 warnings; `nextest -p client` after the fixes |
| `rs-fit.mjs` | **Yes** | 46/46 both modes on the final build |
| Pictures and frames | **Yes** (two open game points) | `render.mjs` 3 rounds: RS GPU and CPU lower at every pose and preset (orbit-day 2.9–3.1 ms GPU against 4.7, town-day 12.4 against 27.8, 783 m 8.9–9.3 against 11.1–11.5). In throughput the worker's fps at 400/783 m is under the TS (93 against 105 at 783 m Medium; frames in flight) and the main thread's p99 is 140–183 ms (U-08D); with vsync at 783 m RS 96 / 93 fps against 79, p99 25 / 17.6 against 33. Pairs town-day 3.1–3.2, 783 m 0.93, garden at night 0.6, outside/inside/basement at 22:00 0.5–1.2 |
| Sizes | **Yes** | client.wasm 7,473,366 B gzip / 21.77 MB raw (≤ 10 / 30 MB), shell 84,331 B (≤ 120 KB, plan 90 KB), all under budget, `ci-wasm-size.sh` passes |

**P4 is not met**: only the editor's speed holds it back (4 of 14 edits slower than the TS by 0.05–0.35 s), and the
step-2 difference after the edit session is not settled. Every function runs with the TS's selectors in both thread
modes, and every New game step, Creation and the menus are now faster than the TS production build.

### Fixed in this check (committed)

| Found | Fix | Commit |
|---|---|---|
| 16 client files not rustfmt-clean | `cargo fmt` over the client crates | 71dcd5934 |
| Step 4's portraits slower than the TS's: the studio's set fetched only when step 4 asked for a face | Loaded from step 2 on (`setup/faces.rs` `warm`) | 7a12d5eb3 |
| Step 3's figures, summary and tags kept the proposal's numbers after in-place edits | Filled again when the settled town is taken on (`setup/editor.rs`) | b41c7af32 |
| `loading.mjs --thread main --back` lost the first "Quit to main menu" click (2 of 4) | The tool's: the mirror's 10 Hz box sat where the pause menu's slide starts; it waits for the slide on RS | 0beac69cc |

### Still open, in order

1. Editor speed: step 2's one-way and avenue edits (RS 1.68–1.92 s against 1.61–1.80), swap a park's town shown (1.02–1.05
   against 0.86); measured against the TS dev server (render-plan/notes/U-08B.md, U-07J.md: the sim's World after the
   restart, `Ground::relay`, the street's static parts replanned whole).
2. Back in step 2 after the edit session: TS 61 roads / 0 edits, RS 60 / 4 for the same town and edits up to the
   build-ups (`addedStreets` / `added_streets`, `create.mjs`'s session): find which client's layout takes step 3's
   removed street right.
3. Game, not P4: the worker's throughput fps at 400/783 m under the TS (the frames-in-flight limit, FIX-P2-A), the main
   thread's throughput p99 140–183 ms (U-08D); vsync numbers are better than the TS's.
4. Creator's game after Move in: the town-centre flat's lot paved on the TS, lawn on RS (looked at once, not followed).
5. Pictures still over the line but not faults: step 5's kept drive and path (owner), scroll thumbs, glyphs, the creator
   stage's idle glance (a held clock on both dev pages), the town behind Creation drawn sharper on RS.
6. Tools: `land.mjs` and the edit session cannot run on the TS production build (TS-module helpers); `create.mjs`'s own
   step 4/5 pairs come after Build again (another town each): pair with `--shots 4,5,lot` as `p45` did.

## check:P4d (2026-12-03): after U-08F

On `feat/render-rs` 8fa22af88 (U-08F merged), with this check's commits on top: cd0438f4b, 5fa7c5724 (below); `cargo
fmt` over the client crates changed nothing. M3 Pro, Chromium headless on the real GPU, one browser at a time on a
quiet machine; RS the release bench build in both thread modes, TS the production bench build (unchanged since
check:P4c: no TS input changed) for every pair and time it can run, its dev server where a tool needs TS modules (the
layout/edit sessions, `land.mjs`'s game part, Creation's TS side, the dev pages). **The M1 refused ssh the whole check**:
native cargo and the builds ran here (`M1_RUN=local`, `m1-wasm.sh`'s fallback). Rows, times, sizes and every pair:
`bench-results/rs-P4d/compare.md` (not in git; `m1.sh`, `run.sh`, `pair.py`, `render-table.py` beside it).

| Area | Met? | How it was checked, what holds back |
|---|---|---|
| Menus | **Yes** | `rs-newgame.mjs` 12/12 both modes (up 6.7 / 6.8 s, back 284 / 285 ms, Continue 215 / 801 ms); `loading.mjs --back` 3/3 both: Continue 0.74 / 0.69 s against the TS's 2.38; boot 0.44 / 0.47 s against 1.15 |
| Five steps: the flow | **Yes** | `rs-setup.mjs` 27/27 both modes, both builds; `create.mjs` steps 1–5 and step 5's lot clean both modes with the TS's selectors; `loading.mjs` through all five both modes |
| Five steps: as fast | **Yes** | Every step faster than the TS production build: land 1.43 / 1.58 s (TS 1.75), layout 3.47 / 3.55 (5.76), town 4.67 / 4.76 (5.86), portraits in view 0.26 / 0.29 (1.59), all 1.54 / 1.55 (1.76), step 5 0.30 / 0.47 (0.88), Move in 3.68 / 4.19 (11.36), Build again 4.0–4.3 (8.3); small, medium and city likewise |
| Five steps: as the TS shows them | **Yes** (differences accepted or tools') | Pairs at 1920 × 1080 and 740 × 1000 as check:P4c's to the hundredth (steps 1–3 3.2–5.9 mean, step 4 4.6–5.6, step 5 4.0–5.6). Left: scroll thumbs, glyphs and "≈", step 5's kept drive and path (owner), panes scrolled apart by Playwright |
| Editor (layout, town editor, cards, ghosts, land palette) | **No: as fast** | Works in both modes with the TS's selectors (layout and edit sessions two rounds, `land.mjs` no faults); the same three world faults as the TS; back in step 2 RS 60 roads / 3 edits, the TS's layout the same (its step-2 report 61 / 0 is the TS's, U-08F). U-08F's step 2 one-way and avenue now beat the TS (town shown 0.70–0.77 s against 0.84–1.07). **Still slower than the TS dev server: swap a park (town shown 0.90–0.93 s against 0.67–0.69, built again 1.42–1.50 against 1.31–1.32), undo's and clear's town shown (+0.04–0.11 s), the main thread's build-up (village) and clear built again (+0.02–0.08 s)**; the other 9 of 14 faster (Move the town 3.26 s against 5.76) |
| Creator | **Yes** | `rs-creator.mjs` 21/21 RS checks both modes (29 with the TS); open 0.20 / 0.12 s (TS 0.67), Move in 3.7 / 4.3 s (TS 11.9). The flat's lot in the game now paved with its front path as the TS's (U-08F) |
| Previews | **Yes** | 118 portraits in 0.65 / 0.70 s; previews 0.89 / 2.7 %, catalogue 1.06 / 3.2 %; creator stage 4.30 / 3.96 (the idle glance's phase) |
| World pins | **Yes** (carried) | Not run again: no world, sim or TS input changed since check:P4c (`macro_` 22 passed, `g07.ts` 35 pins, `macro.json` unchanged there) |
| Tests, lint | **Yes** | nextest 3,747 / 3,747; after the fix `-p client-render -p client-scene` 896 / 896; clippy `--workspace --all-targets` 0 warnings before and after |
| `rs-fit.mjs` | **Yes** | 46/46 both modes, both builds |
| Pictures and frames | **Yes** (game points as before) | `render.mjs` 3 rounds (+ a 4th on the fix build): RS GPU and CPU lower at every pose and preset (orbit-day 2.8–3.0 ms GPU against 4.5–4.6, town-day 11.8–12.1 against 26.5–28.2, 783 m 8.5–8.7 against 10.7–10.9). Throughput fps at 783 m in the worker under the TS (98 / 96 against 107 / 103) and the main thread's p99 131–198 ms at 400/783 m: game, not P4 (FIX-P2-A, U-08D; vsync ahead). Pairs town-day 3.1–3.2, 783 m 0.93, garden at night 0.6, outside/inside/basement at 22:00 0.5–1.25 (after the fix) |
| Sizes | **Yes** | client.wasm 7,477,366 B gzip / 21.78 MB raw (≤ 10 / 30 MB), shell 84,331 B (≤ 120 KB, plan 90 KB), `ci-wasm-size.sh` passes |

**P4 is not met**: only the editor's speed holds it back (swap a park by 0.1–0.26 s, undo's and clear's town shown by
0.04–0.11 s, two main-thread build-ups by under 0.08 s, against the TS dev server). Everything else holds, every New
game step, Creation and the menus faster than the TS production build.

### Fixed in this check (committed)

| Found | Fix | Commit |
|---|---|---|
| The basement at 22:00: the lot's front path drawn across the dug pit (a25e10f71 put the viewed lot's paths and paving into the chunk's ground, which never hides) | The lot's ground goes with the lot's share, hidden with it while the basement is in view (the TS hides its lot's ground there); basement pair 0.69 → 0.49 | cd0438f4b |
| `rs-creator.mjs` stopped on the crash screen without the cause | Prints the page's last console lines on an error | 5fa7c5724 |

### Still open, in order

1. Editor speed against the TS dev server: swap a park (the sim's World built again after the restart not overlapped
   with the ground's relay; `Ground::relay` and the street's static parts replanned whole: render-plan/notes/U-08F.md),
   undo's and clear's town shown, the main thread's build-up (village) and clear.
2. Creator's game: the flat's ground floor below the floor in view a bare slab on the TS, a wooden floor with a cabinet
   on RS (as at check:P4c); not settled which is right.
3. Tools: `rs-creator.mjs --url <TS build>` loads the RS from that build's own `rs/` (stale after any Rust change: its
   missing files answer with `index.html`, and the RS panics reading it, `characters/data.rs` 419); run it against the
   dev server. The RS reads a fetched body without its status (a 404 panics). `rs-home.mjs` on the TS production build
   timed out once on "Snug".
4. As before, not P4: throughput fps/p99 (FIX-P2-A, U-08D); the TS's step 2 after the edit session not attached again;
   the creator stage's idle glance (a held clock on both dev pages); `land.mjs`/sessions need the TS dev server.
5. The M1 refused ssh (port 22) through this check.

## check:P4e (editor) (2026-12-03): after U-08G

Editor speed only; every other area carries over from check:P4d (no input of theirs changed but the editor's stage
remake). On `port/p4-edit` 268aabf2f (U-08G: 38168baf0, 5400cfe2a, ba94b760e, 6cedf3628), this Mac (the M1 refused
ssh), the release bench build in both thread modes against the TS dev server, the edit session three rounds with the
before build (2e0bb6041) alternated: render-plan/notes/U-08G.md.

| Area | Met? | How it was checked, what holds back |
|---|---|---|
| Editor (layout, town editor, cards, ghosts, land palette) | **No: as fast** (closer) | 10 of 14 edits beat the TS dev server in both modes (Move the town 3.36 / 3.37 s against 5.85; build-up village now 1.08 / 1.02 against 1.12). **Still behind, town shown: swap a park 0.85 / 0.83 s against 0.69 (built again 1.33 / 1.43 against 1.32), undo 0.97 / 1.02 against 0.90, clear 1.02 / 1.02 against 0.96, remove a lot 1.05 / 1.05 against 0.95**; built again those three at or ahead of the TS (main-thread clear +0.03 s). Pictures before/after unchanged (the edit session's shots paired in every round) |
| Checks on the after build | **Yes** | `rs-fit.mjs` 46/46 both modes; `rs-setup.mjs` 27/27 both; `create.mjs --client rs` clean both (the worker's first run lost step 3's wheel zoom to a tag under the pointer, as the TS once in check:P4d; clean again); `land.mjs --client rs` no faults both; nextest 3,747/3,747; clippy `--workspace --all-targets -D warnings` clean; `cargo fmt --check` clean; `ci-wasm-size.sh` passes (release build: client 7,478,408 B gzip, +1,042 B on check:P4d) |

**P4 is not met**: the editor's speed alone holds it back, now by 0.15 s on swap a park and 0.05–0.11 s on the town
shown of undo, clear and remove a lot. What is left is the new game's `World::new` and the town worker's assemble the
TS does not do (its stage shows the settle's preview); closing it means relaying the stage from the settled draft while
the sim starts behind it.
