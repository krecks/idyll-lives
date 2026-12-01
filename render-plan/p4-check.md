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
