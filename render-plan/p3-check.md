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

## Pictures

`bench-results/rs-p3b/shots`: `ts`, `rs` (worker), `rs-main` (main thread), `rs-fixed` (85346ef22), side by side in
`sheet` (1-menu to 7-subtitle); `storeys/{ts,rs,sheet}` (open, ground; rs also build-upstairs, bought-upstairs);
`rs-graphics` and `g/sheet` (6-after-load at High on 85346ef22); `rs/failed-restart keys.png` (the panic on
b7f769288). The first check's: `bench-results/rs-p3/shots`.
