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
