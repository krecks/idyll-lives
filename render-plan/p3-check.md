# P3 check: is "the game" met?

Milestone P3 (RUST-PLAN.md 8.1): "A saved game plays from Continue: session, HUD, Build mode, saves, settings, sound,
voices." Checked 2026-11-30 on `feat/render-rs` 3bf80873a (P3-FIT merged), M3 Pro, Chromium 1248 headless on the
real GPU, the release bench build (`cargo client-loader --bench`). Each step pictured on both clients and the pairs
looked at; the named tools run on both; the bench rows and sizes in `bench-results/rs-p3/compare.md` (not in git:
`bench-results/` is ignored; the scripts are there too: `run.sh`, `run2.sh`, `ts-fit.mjs`, `compare.py`).

## Verdict per area

| Area | Met? | How it was checked, what holds back |
|---|---|---|
| Continue on a TS-written save | **Yes** | `rs-fit.mjs` 46 of 46 (after this check's fixes): the menu offers the TS save with its picture, Continue to the game in 6.8 to 7.1 s; and back, the TS continues the Rust save with what was built |
| Session (clock, speed, Space, Escape ladder) | **Yes** | Same checks on both clients; the pictures agree |
| HUD (top bar, cards, panel, planner) | **Yes, with differences** | Works; the faces are initials (no portraits); the cards are sized by their words (the TS's are one width); the trait chips have no colours |
| Select a resident | **Yes, ground storey only** | A card opens the panel. The opening view is "Floor 1" with the house drawn at the ground storey (P3-FIT gap 1): the upstairs residents are not seen, and the TS's selection marker over them is missing |
| Build mode (buy, move, wall, paint, undo) | **Yes** | Both clients buy, move, build a run of 3, paint and undo through the same ARIA names. The rs dock's Undo and Redo arrows look disabled while there is something to undo (the TS's are dark) |
| Saves (save, load, export, import, autosave on leaving) | **Yes** | Both; the rs save carries its own picture |
| Settings applied in the game | **Partly** | 24-hour clock, master volume, voices: applied at once on both. **Restart keys**: Graphics (both clients) shows the "next time you start or load a game" notice on both, and the TS applies it at the next game load (Save and quit, Continue: `high`), **the Rust client does not** (still `medium`: the renderer's preset is fixed when the page starts, `main_loop.rs` `Renderer::new`; no reconfigure). Graphics API (`renderer`): the TS's only (the Rust client is WebGPU-only by plan). Two defects found and fixed (below) |
| Sound | **Yes** | The worklet mixer runs, the world's loops, steps and cars play, master volume reaches the mixer (not compared by ear) |
| A resident speaks (voice, lip-sync, subtitle) | **Yes, but framed badly** | rs: the clip on the voices' bus, 22 mouth shapes, the line in the bubble, gone at the end. The picture: the follow camera keeps the speaker's head at the top edge and the **bubble is clipped by the top of the screen**, under the HUD's clock, with no tail; the TS frames the speaker in the middle with the bubble over the head. Needs the voice model under `web/public/voice` (gitignored; the first run failed on its absence: "compressed data was not valid") |
| `gameplay.mjs` | **Yes** (different entry) | Both pass; the rs entry is the village save (no New game), the TS's New game: not the same world |
| `create.mjs` (Build steps) | **No (P4)** | The TS run needed a fix (below) and passes; the Rust client has no New game, so no run |
| `loading.mjs` | **Yes, slower back in** | Both pass. Continue after Save and quit: **rs 6.1 s against the TS's 2.4 s** (the Rust client loads the game afresh) |
| `render.mjs --hud 1` | **Yes** | rs holds 120 fps with the HUD and with Build mode's catalog; the TS drops to 71 fps in Build mode with its DOM dock |
| `steps.mjs` | **No** | On rs `__bench.load` loads nothing (0.0 s), 4 draws and the same hash at both poses, real-time frames (P3-FIT gap 5) |
| Pass 14 at 2160p, pixel ratio 2 | **Yes for the HUD, open for dialogs** | HUD +0.0 ms, the map +0.0, the journal +0.22 ms (GATE-2: 0.2); Build mode's interface-only frames 2.1 to 2.5 ms over Live's, a reading U-04 called unusable (overlapping passes): not settled |
| Size budgets (1.6) | **Yes** after the owner raised them (2026-11-30: `client.wasm` ≤ 6.0 MB gzip, shell ≤ 90 KB); was No against 3.0 MB / 80 KB | `client.wasm` 4.97 MB gzip (budget 3.0), `client-shell.wasm` 82.4 KB (80). Rust game code 6.73 MB gzip against the TS's 3.36; with the voices' code 7.19 MB against 10.80 |

**P3 is met for play from Continue on the ground storey; not met as a whole** because of: upper storeys not drawn
(gap 1), the Graphics preset never applied after a change in game, `steps.mjs`' fixed steps, and the size budget.

## Fixed in this check (committed)

| Found | Fix | Commit |
|---|---|---|
| **A switch flipped kept its knob at the left** (the track turned blue, the knob stayed): an element's `shift` changed with no placing of the tree (`build.rs` set `repaint`, the place is in `layout::place_node`). Every switch in the kit, e.g. Settings' "Resident voices" | `ui.replace` when the shift changes; test `a_switch_flipped_moves_its_knob_across` (fails without the fix) | 703ac4914 |
| **Every volume slider in Settings was 0 px wide** (the slider grows across its row, the control's row has no room): no track, the thumb alone | The volume control a 160 px row | 703ac4914 |
| `create.mjs` failed on the TS: `__townEditor.draft is not a function` (T-01 made the getters `draft` and `settling` calls) | Read as a call where it is one, else as the value | 9558243ec |
| `rs-fit.mjs`: "back in Live" checked after 600 ms flaked (passed in 3 s); no pictures of speed, panel, undo, import | Waits up to 3 s; the four pictures added | 9558243ec |

## Most important gaps, in order

1. **Upper storeys not drawn** (P3-FIT gap 1): a continued game opens on a storey it does not show.
2. **The opening camera faces the house from another side than the TS's**: `__camera().alpha` -1.948 (rs, the
   default `-0.62 pi`) against -0.430 (TS) on the same save, same target and radius. The lot view keeps
   `DEFAULT_ORBIT` ("framing the lot is the session's (G-10)"). A port of the TS's `framingAlpha` (entry side,
   -0.12 pi) gave 1.497, not the TS's -0.430, so the TS's opening angle comes from somewhere else: not changed here.
3. **Graphics (and Shading) never apply after a change in the game**, not at the next load as the notice says: the
   renderer needs a `configure`, or a new renderer at a game's start (G-10 / R-xx).
4. **Speech bubbles off screen**: the follow framing puts the speaker's head at the top; the bubble is clipped and
   has no tail (P3-FIT gap 16).
5. **Continue after Save and quit takes 6.1 s against 2.4** (the game rebuilt instead of kept warm).
6. **`steps.mjs` does nothing on rs** (fixed-step playback, gap 5).
7. **Sizes**: `client.wasm` 66 % over budget (T-05 / the owner).
8. Smaller: no portraits; Undo and Redo look disabled; the menu shows no town still (the TS shows the town);
   trait chips without colour; Settings lacks the voice model's status, Hear a sample and Speed test.

## Pictures

`bench-results/rs-p3/shots/ts` and `shots/rs` (same names, 1600 x 900), side by side in `shots/sheet` (`cargo shots
sheet`): 1-menu, 1-game, 2-speed, 2-panel, 2-planner, 3-ghost, 3-bought-moved, 3-wall-drag, 3-wall-painted, 3-undone,
4-load-game, 4-imported, 4-loaded, 5-settings, 6-restart-notice, 6-after-load, 7-subtitle; rs also 4-save-picture.jpg
and 8-ts-continues. The rs 6-* pictures are of the build before the switch fix.

Not run: Firefox, Safari, touch, a screen reader. The TS voice line was put through its private `say` (`?debug`).
