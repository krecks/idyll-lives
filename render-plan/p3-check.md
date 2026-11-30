# P3 check: is "the game" met?

Milestone P3 (RUST-PLAN.md 8.1): "A saved game plays from Continue: session, HUD, Build mode, saves, settings, sound,
voices." First checked 2026-11-30 on `feat/render-rs` 3bf80873a (P3-FIT merged); **re-checked the same day on
b7f769288 after the fix packages FIX-P3-A (storeys, camera), B (Graphics live), C (bubbles, faces, Undo, menu still)
and D (Continue kept warm, fixed steps)**, all four merged. M3 Pro, Chromium 1248 headless on the real GPU, the release
bench build (`cargo client-loader --bench`), other agents' builds on the machine meanwhile. Each step pictured on both
clients and every pair looked at (plus an upper-floor pose, Graphics Medium to High in the same page, a resident
speaking); the named tools run on both. Rows and sizes: `bench-results/rs-p3b/compare.md` (before:
`bench-results/rs-p3/compare.md`; not in git, the scripts beside them: `run.sh`, `ts-fit.mjs`, `compare.py`).

## Verdict per area (re-check)

| Area | Met? | How it was checked, what holds back | First check |
|---|---|---|---|
| Continue on a TS-written save | **Yes** | `rs-fit.mjs` 46 of 46 on the worker and 46 of 46 on the main thread: the menu (now over the shipped Elmview still, as the TS's) offers the TS save, Continue to the game in 6.0 to 6.6 s; and back, the TS continues the Rust save with the chair put down | Yes |
| Opening view | **Yes** | `rs-storeys.mjs` 15 of 15: opens on Floor 1 at alpha -0.4296 (the TS's -0.4296), the upper storey drawn with the cutaway; the `1-game` and `open` pairs show the same house from the same side | No (ground storey, other side) |
| Session (clock, speed, Space, Escape ladder) | **Yes** | Same checks on both clients; the pictures agree | Yes |
| HUD (top bar, cards, panel, planner) | **Yes, small differences** | Portraits on the cards, the panel and the planner's pills; cards one width; trait and perk chips coloured. Left: the rs panel is taller (needs in 2 columns, the TS's 4) | With differences |
| Select a resident, storeys | **Yes, but the basement** | Residents and things upstairs drawn and picked, PageDown / PageUp in 10 to 14 ms with no lot built, a chair bought upstairs. **A basement in view is drawn as the ground storey** (FIX-P3-A's open point; the village home has none) | Ground storey only |
| Build mode (buy, move, wall, paint, undo) | **Yes** | Both clients through the same ARIA names; Undo and Redo now drawn whole while there is something to undo | Yes |
| Saves (save, load, export, import, autosave on leaving) | **Yes** | Both; the rs save carries its own picture. A loaded game opens on the storey it was saved at (Ground) where the TS opens the household's (Floor 1) | Yes |
| Settings applied in the game | **Yes** (after this check's fix) | 24-hour clock, master volume, voices at once on both. **Graphics Medium to High in the same page**: on b7f769288 the next game (Save and quit, Continue) **panicked** (`draws.rs:716` index out of bounds: the side core had 2 phases, drawn in 4; High's second mirror reached past the end); fixed in 85346ef22, then `applied at the next load (high)`, no panic, the High picture looked at. Graphics API: the TS's only (WebGPU-only by plan). Settings' Voices page still lacks the voice model's status, Hear a sample and Speed test | Partly (Graphics never applied) |
| Sound | **Yes** | The worklet mixer, loops, steps and cars, master volume (not compared by ear) | Yes |
| A resident speaks (voice, lip-sync, subtitle) | **Yes, the picture still off** | The clip on the voices' bus, 22 mouth shapes, the line in a bubble with its tail, gone at the end. The bubble is kept on the canvas, but **drawn under the HUD's clock** when the speaker's head is near the top (both rs runs: the line half hidden); in the rs runs the followed speaker had walked on (a 1.2 m follow gap at the closest zoom puts the head off the top), the TS's stood still. The TS's bubble is drawn over its HUD | Framed badly, clipped, no tail |
| `gameplay.mjs` | **Yes** (different entry) | Both pass; rs GPU 4.74 ms, main thread 1.8 %, footprint 1,506 MB (TS 11.84, 32.7 %, 1,985 on a New-game world) | Yes |
| `create.mjs` (Build steps) | **No (P4)** | The Rust client has no New game | No (P4) |
| `loading.mjs --back` | **Yes** | Continue after Save and quit **0.73 s (0.24 to 0.74) against the TS's 2.46 s** (was 6.1 s); entry 6.0 s, boot 0.36 s | Slower back in |
| `render.mjs --hud 1` | **Yes** | rs 119 fps with the HUD and with Build mode's catalog, CPU 0.93 to 1.37 ms; the TS 79 fps in Build mode | Yes |
| `steps.mjs` | **Yes, with open points** | Loads the state (6.0 / 7.0 s), steps 600 ticks (minute 1075 to 1083 as the TS), `home:24` the same hash both runs; `centre:60` one of two hashes (compare means); 600 frames in 10.3 s against 4 to 5 s; draws not like for like with the TS's | No (measured nothing) |
| Pass 14 at 2160p | **Not re-run** | First check: HUD +0.0 ms, journal +0.22 (GATE-2 0.2), Build mode's interface-only readings unsettled (U-04); FIX-P3-C measured the HUD with faces at +0.10 to +0.17 ms over 30 s | Yes for the HUD |
| Size budgets (owner 2026-11-30: `client.wasm` ≤ 6.0 MB gzip, shell ≤ 90 KB; later that day raised to ≤ 10 MB gzip, ≤ 30 MB raw) | **Yes** | `client.wasm` 5.07 MB gzip (+0.10 from the fixes), `client-shell.wasm` 82.4 KB. Rust game code 6.84 MB gzip against the TS's 3.36; with the voices' code 7.29 MB against 10.80 | Yes after the raise |

**P3 is met**: a saved game plays from Continue on every storey from the ground up, with session, HUD, Build mode,
saves, settings (Graphics included, after this check's fix), sound and voices; the named tools run on both clients
but `create.mjs` (P4, New game). Not met in full detail: a basement in view, the speech bubble under the HUD, and the
items under "Still open".

## Fixed in the checks (committed)

| Found | Fix | Commit |
|---|---|---|
| **Graphics Medium to High, then Save and quit and Continue in the same page: the game panicked** (`draws.rs:716`, len 20 index 20). The lot's side core (the street, movers, signals: `Lot::side_with`) was made with 2 phases and drawn in the lot's 4; a later phase indexed the next view's bundles, and at High's second mirror (the last view) past the end. At Medium it aliased silently (bundles of other views recorded again) | The side core has `PHASES`; `Draws::draw` asserts the phase is the core's | 85346ef22 |
| **A switch flipped kept its knob at the left** (`build.rs` set `repaint` on a `shift` change, the place is in `layout::place_node`) | `ui.replace` when the shift changes; test `a_switch_flipped_moves_its_knob_across` | 703ac4914 |
| **Every volume slider in Settings was 0 px wide** | The volume control a 160 px row | 703ac4914 |
| `create.mjs` failed on the TS: `__townEditor.draft is not a function` | Read as a call where it is one | 9558243ec |
| `rs-fit.mjs`: "back in Live" flaked at 600 ms; four pictures missing | Waits up to 3 s; the pictures added | 9558243ec |

## Still open, in order

1. **Speech bubble under the HUD**: drawn below the top bar's clock when the head is near the top; the TS draws it over
   the HUD. With the follow gap at the closest zoom a walking speaker's head leaves the top of the screen.
2. **A basement in view drawn as the ground storey** (pit, dug ground, light underground not wired; FIX-P3-A).
3. **`steps.mjs`**: `centre:60` not repeatable to the hash; 600 frames 2 to 2.5 times the TS's time (one a refresh);
   the draw counts 4 to 6 times the TS's, not explained.
4. **Look differences seen in the pairs**: one bed's blanket on Floor 1 white where the TS's is green; the Settings
   Voices page without the model's status, Hear a sample, Speed test; the panel's needs in 2 columns.
5. A loaded game opens on the saved storey, the TS on the household's.
6. Not re-run here: pass 14 at 2160p (`rs-hud.mjs`, `rs-buildui.mjs --measure`); Firefox, Safari, touch, a screen
   reader.

## Short re-check after FIX-P3-E (brightness) and FIX-P3-F (basement)

2026-11-30 on 0fa01be00 (both merged), release bench build, TS production build for the pictures; rows in
`bench-results/rs-p3c/compare.md` (not in git; `run.sh`, `metric.py`, `pairs.py` beside it). Every pair looked at.

- **Brightness: met.** `rs-light.mjs --prod` (the village save continued on both, Classic, Medium, `hud=0`, time held):
  at 08:00, 12:00, 18:00 and 22:00 outside (Floor 1) and inside (the ground storey's rooms) mean 0.85 to 1.64 of 255,
  1.5 to 3.7 % of pixels over 8, rs/TS brightness 0.99 to 1.00, in the worker and on the main thread (the line: 2,
  5 %). Was 0.70 of the TS's at dusk, mean 24 to 25.
- **Basement: met.** The basement storey in view on the same save at the same four hours (new pose in `rs-light.mjs`,
  488ede4bf): mean 0.55 to 0.74, 0.2 to 0.8 % over 8, both thread modes; the pit, its earth walls, the dug lawn and the
  house above gone as the TS draws them. `rs-basement.mjs` on the generated basement house: all 8 checks, PageDown
  6 ms, the rooms down there lit by their lamps as the TS's (3.95 mean with the HUD in the picture); on the village all
  6 checks.
- `rs-fit.mjs` 46 of 46 in the worker and on the main thread.
- `render.mjs --shots` (Medium, `ref` and `play` sets): the poses did not move; with `look=classic` and `look=soft` on
  both every pair is FIX-P3-E's to the hundredth (0.56 to 1.40 mean but `town-day`). **Without `look=` the clients
  draw different looks**: the TS bench page the setting (Classic), the Rust bench page Soft (`lot_view.rs`, since
  FIX-P3-B), so such a pair is 0.58 to 0.87 of the TS's brightness, mean 18 to 28. Not changed: the bench page's
  default is the owner's call; until then name the look in `render.mjs` comparisons.

Still open from this check, besides items 1 and 3 to 6 above (item 2 is done):

1. `basement-22`: in the Rust client a lamp's light pool hangs over the pit's far corner by the porch; the TS's stays
   on the porch.
2. `town-day` (all looks, 6 to 7 mean, 20 % over 8): the Rust town view draws the town places' paved lots and squares
   lighter than the TS's.
3. The garden tree (and its shadows) missing on the Rust lot (FIX-P3-F's open point), seen in `outside-18` and the
   basement pairs; FIX-P3-F's other open points (pads' stone edges not dug, town view, cars on the pit, regrown plants)
   not looked at here.

## Pictures

`bench-results/rs-p3c/shots` (this re-check: `light`, `light-main`, `basement-village`, `basement-gen`, `render/*`,
each with a `sheet*` of the pairs side by side). `bench-results/rs-p3b/shots`: `ts`, `rs` (worker), `rs-main` (main thread), `rs-fixed` (85346ef22), side by side in
`sheet` (1-menu to 7-subtitle); `storeys/{ts,rs,sheet}` (open, ground; rs also build-upstairs, bought-upstairs);
`rs-graphics` and `g/sheet` (6-after-load at High on 85346ef22); `rs/failed-restart keys.png` (the panic on
b7f769288). The first check's: `bench-results/rs-p3/shots`.

**Owner, 2026-11-30:** the Rust bench and game pages now draw the Shading setting when no `?look=` is named, as the TS's do (Classic by default); before, a bench page without `?look=` drew Soft and its pairs with the TS came out 0.58 to 0.87 of the TS's brightness.

## Short re-check after FIX-P3-G (HUD, looks) and FIX-P3-H (steps, draws)

2026-11-30 on ddccc92cb (A to H all merged), release bench build (built on the M1), TS dev server for the fits and
`steps.mjs`, production build for `render.mjs`; rows in `bench-results/rs-p3d/compare.md` (not in git; `run.sh`,
`pairs.py` beside it). Every pair looked at.

- `rs-fit.mjs` 46 of 46 in the worker and on the main thread; `ts-fit.mjs` 19 of 19.
- **Bubble near the top: as the TS.** Both draw it half under the clock and the place pill. The rs speaker was again
  hidden behind the house wall at the top edge when pictured (the TS's stood in view): framing, still open.
- **Voices page: met** (model status, Hear a sample, Speed test; buttons not pressed here). **Needs: met** (4 columns,
  the panel within a few px of the TS's). **The bed: met** (the sleeper's quilt sage on both).
- **Loaded storey: as the TS by rule** (both follow the selected resident; rs Finn was out, TS Finn upstairs), so the
  pair still differs.
- **`steps.mjs`: met.** rs `home:24` 99b4012d and `centre:60` 3762ef7f in all 4 runs each (two invocations), 722 / 812
  draws (TS 768 / 720), 600 frames in 3.3 to 4.1 s (TS 4.3 to 6.6 s); the TS's `home:24` gave two hashes.
- `render.mjs --hud 1` Medium: rs 119 fps orbit and Build mode, CPU 1.56 / 0.97 ms, 788 / 689 draws; TS 118 / 88 fps.
- **Pass 14 at 2160p (GATE-2): met** without vsync (HUD -0.03, map +0.07, journal +0.14 ms over the empty pass); at
  vsync 60 the empty pass alone swings 0.9 to 1.7 ms over three runs, so those readings do not settle it.

Still open from this check: the speaker's framing at the closest follow; rs orbit-day CPU 1.56 ms against 1.37 at
rs-p3b (likely FIX-P3-H's moving-camera bundle checks, not split); FIX-P3-H's open points 1 to 6 (town view 2,730
draws at 783 m); from the E/F re-check the porch lamp pool over the pit, the paved town lots lighter, the missing
garden tree; Firefox, Safari, touch, a screen reader.
