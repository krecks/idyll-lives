# P3-FIT P3 end to end

Branch `p3/fit` (worktree `idyll-lives-worktrees/p3-fit`), from `feat/render-rs` at 59a9425dc (A-04, A-06, U-02 to
U-06, AU-02, AU-03, ML-02 to ML-05, R-20, G-10 to G-12 merged). Not a plan row: the last P3 package, to make "a saved
game plays from Continue" hold end to end and to list what is left. The list is `render-plan/p3-fit.md`.

2026-11-30, M3 Pro, Chromium 1248 headless on the real GPU (Playwright 1.64.1), this worktree's own Vite server (port
5560, started and stopped by each tool).

## What was found and fixed

Every P3 package passed its own check on its own page. Put together and played from Continue, these did not hold:

| Found | Fix | Where |
|---|---|---|
| **The planner opened nothing in the game.** The bar's Planner button, P and a card's block set `live.planner_open`; no screen read it (U-05's screen lived on its dev page only) | The planner built over the HUD from the session: the player's household's residents who plan (no babies), the household's routines, what is worn out at home; its `Cmd`s done on the session (`set_routines`, `skip_household_routine`, the goals, the purchase, `open_catalog`, Build, `repair`); the session opens and shuts it (the bar, P, Escape's ladder, Build mode); its icons asked for as they are first needed | `app/src/main_loop/shell_ui.rs` (`planner_view`, `planner_do`) |
| **Subtitles were not drawn** (ML-05's "not met"): the director's lines were kept for `__voices.stats` only | Each subtitle handed to G-12's `Bubbles::say` for its length and the linger | `lot_view/voices.rs` (`take_said`), `lot_view/play.rs` |
| **A spoken line did not wrap**: one line 330 px wide, cut at the bubble's 240 px | The words' own most width (the bubble's less its padding and the icon) | `client-game/src/overlays.rs`; test `a_line_said_wraps_in_its_bubble` (fails without the fix) |
| **Settings changed in the game did not reach the game being played.** They were written and applied to the interface's size, the resolution and the frame cap only: the HUD's clock kept its format, the mixer its volumes, the voices stayed off until the next load, free will and the camera's watching were the old ones | `Ask::Settings` also hands them to the session (`Session::apply_settings`: free will, super speed, the director), which the sound, the voices and the HUD read | `shell_ui.rs`, `LotView::play_settings` |
| **The camera turned while a wall was drawn.** Build mode takes the left button from the camera on a drawing press (`setLeftDragCamera(false)`), but the lot view applied that in the next frame, after the camera had heard the press and begun a turn: the picture went round under the pointer (the run still landed, as picks follow the camera). `rs-buildmode.mjs` read `leftDrag` false and did not look at the camera | The left button is taken before the camera hears the event | `lot_view/play.rs` (`play_event`) |
| **The session's toasts were shown by nobody**: what the simulation refuses ("nothing can stand on the stairs"), a blueprint kept, the voices stepping down. They were logged | Each handed once to the screens' toasts (the same words afresh, not twice) | `shell_ui.rs` |
| **A save written by the Rust client kept the picture of the save it was opened from** (a TS picture, or none) | R-20's thumbnail job on the game's device: asked as a save is written (320 × 200, JPEG at 0.8, without the interface), the save waits for it; given up when no frame draws it or the page goes hidden (the old picture stays) | `lot_view/save_picture.rs` (new), `shell_ui.rs` (`save`) |
| **Hiding or leaving the page saved nothing** (the session's leave autosave is off under the screens' own saver) | The screens autosave when the page goes hidden, at most once a minute, with the picture the slot had | `shell_ui.rs` (`left`), `main_loop.rs` |
| Money coming and going made no sound (`TopBar.svelte`'s `play`) | `moneyIn` / `moneyOut` on a change of the funds in Live | `client-ui/src/screens/live/mod.rs` (`take_coin`), `shell_ui.rs` |
| **`render.mjs --client rs --hud 1` measured no interface**: the Rust bench page never had one | A bench page keeps the game's interface when asked (`hud=1`, `hud=game`): the HUD and Build mode's screens over the bench's game, no menu | `shell_ui.rs` (`over_bench`), `main_loop.rs` |
| The bench's `build` scenario (`cam=build`) left the game in Live (the TS's bench calls `controls.setMode('build')`), so with the HUD it showed no dock | The game goes into Build mode as it is revealed on such a page | `lot_view.rs`, `lot_view/play.rs` |
| `gameplay.mjs --client rs` wrote its report and never ended (its file server kept the process alive) | Stopped at the end, as `loading.mjs` does | `tools/bench/gameplay.mjs` |
| `cargo clippy -p client --features bench --all-targets` failed natively on `feat/render-rs` (the voices' calls a native build has not) | `allow(dead_code)` on those methods off wasm32 | `lot_view/residents.rs`, `main_loop/sound.rs` |

New tool: **`tools/bench/rs-fit.mjs`** (README row): the whole of P3 in one page, as `p3-fit.md` lists it.

## Accepted when

The task: "from `/rs/` the menu Continue loads a TS-written save and it plays: session, HUD, Build mode (buy, move,
walls, paint), saves (save, load, export/import), settings, sound, voices with lip-sync and subtitles. Run
`gameplay.mjs` steady-play steps, the `create.mjs` Build steps and `loading.mjs` against `/rs/` with unchanged
selectors; keep the frame cost rules of section 5 (`render.mjs --hud 1` rows)."

**Partial: everything but `create.mjs`, and with the ground storey only.** Release bench build
(`cargo client-loader --bench`) unless said.

| Part | Result |
|---|---|
| Continue loads a TS-written save and it plays, every area named | **Met on the ground storey.** `rs-fit.mjs`: **46 of 46 checks with the client in its worker and 46 of 46 on the main thread** (`--thread main`); its parts also on the dev profile as they were written. Pictures looked at (`--out`): the menu's Continue with the TS save's picture, the game with its HUD, the planner over the game, the chair's ghost and the chair put down, the wall's run and the wall built, Load game with the save's own picture, Settings, the line in the speech bubble over the speaker's head, the TS client continuing the Rust client's save. **Not met for upper storeys**: the lot view draws the ground storey whatever the session has in view (`p3-fit.md` gap 1); the check goes to the ground storey before Build mode and walks a resident onto the lawn before the voices |
| `gameplay.mjs` steady-play steps, unchanged selectors | **Met.** `--client rs --runs 1 --secs 60 --reads 20,45`: the game up by `.hud-root` with `.loading` gone (6.8 s from Continue), 60 s sampled every second (3,628 frames, gap p50 16.66 / p95 16.67 / p99 16.67 ms, GPU 4.07 ms, main thread busy 1.83 %), both collected reads held the simulation's minute and missed nothing; the tool ends by itself now (1 min 24 s, exit 0). Entry: the village save imported and continued (New game is P4) |
| `loading.mjs`, unchanged selectors | **Met.** `--client rs --runs 3 --back`: boot to the menu 449 ms (336 to 530), Continue to the game 6.9 s (6.8 to 7.0), Save and quit 1 ms, Continue again 6.2 s, Quit without saving 1 ms; no long task in any stretch. The game's signal is now the TS's (`.hud-root` there, `.loading` gone; it was `__shell.screen`). The rows New game feeds are not taken (P4) |
| `create.mjs` Build steps | **Not met, and not run.** It has no Build-mode step: every step is New game's (menu → Land → Streets & zones → "Build the town" → households), and the Rust client has no New game (P4: U-07, G-13, G-14). Nothing was faked |
| The frame cost rules of section 5 | **Hold.** Their counts (`__gameStats().session` and `.hud`), from the release runs of `rs-session.mjs` (52 of 52) and `rs-hud.mjs` (43, 1 skipped as before): `storeyFollows` 2 and `storeyUnseen` 0, `townStreams` 1 (at the reveal), `catalogWaits` 1 and `catalogAheads` 1, `uiResyncs` 1 after one hidden tab, `buildTurns` 11, `heldFrames` 614 against `heldChanges` 1, `uiUpdates` 191 of which 139 changed nothing but the clock; the session's share of a frame 0.16 ms mean in the worker, 0.12 on the main thread (as on `feat/render-rs`); the place pill 120 polls in a run, the map's dots 7 (twice a second while open), the camera marker 53 moves against 139 stills, the tags 353 layouts against 232 skips and 88 measures, 0 quiet builds. `render.mjs --hud 1` rows: below |

Earlier packages' checks, again on this branch's release build: `rs-shell.mjs` 28 of 28, `rs-hud.mjs` 43 (1 skipped),
`rs-buildui.mjs` 38 of 38, `rs-session.mjs` 52 of 52, `rs-overlays.mjs` 13, `rs-sound.mjs` 18, `rs-voices.mjs` 15,
`rs-persist.mjs` 48 of 48, `rs-buildmode.mjs` 35 (with `debug-states/` written). No WebGPU validation message, panic
or mirror error in any console.

**Tests.** `tests.md` assigns none to this package. New: `overlays::tests::a_line_said_wraps_in_its_bubble` (the bubble
built headless with the shipped face; it fails without the fix: the words 330 px wide in one line). `cargo test
-p client-game` 48 (1 ignored), `-p client-ui` 74 (1 ignored), `-p client --features bench` 2; clippy `-D warnings
--no-deps` clean on `client-game`, `client-ui` (all targets) and `client` (wasm32 with and without `bench`; native all
targets with `bench`, which failed on `feat/render-rs`); `cargo build --target wasm32-unknown-unknown` of `client`
(the release and the dev profile, through `cargo client-loader`).

## Measures

M3 Pro, Chromium 1248 headless on the real GPU, release profile (`cargo client-loader`, fat LTO, native `wasm-opt`).

**The interface's cost a frame: `render.mjs --client rs --presets medium --scenarios orbit-day,build`, 1920 × 1080,
`--hud 0` against `--hud 1`** (one run of 20 s each; `build` is Build mode with the catalog open).

| How it ran | Scenario | HUD | fps | frame p50 / p95 / p99 ms | CPU ms a frame | GPU ms a frame | pass 14 own ms | glass copy ms |
|---|---|---|---|---|---|---|---|---|
| vsync, worker | orbit-day | 0 | 119.7 | 8.3 / 8.8 / 9.3 | 0.82 | 4.56 | 0.20 | - |
| vsync, worker | orbit-day | 1 | 119.8 | 8.3 / 9.0 / 9.2 | 1.13 | 4.72 | 0.21 | 0.11 |
| vsync, worker | build | 0 | 119.8 | 8.3 / 8.7 / 9.3 | 0.68 | 4.65 | 0.20 | - |
| vsync, worker | build | 1 | 119.9 | 8.3 / 8.9 / 9.3 | 0.75 | 4.81 | 0.28 | 0.11 |
| no vsync, main thread (the full clock) | orbit-day | 0 | 351 | 2.8 / 3.4 / 12.0 | 1.85 | 2.94 | 0.11 | - |
| no vsync, main thread | orbit-day | 1 | 333 | 1.3 / 5.6 / 21.4 | 1.97 | 3.01 | 0.12 | 0.08 |
| no vsync, main thread | build | 0 | 343 | 2.9 / 3.1 / 11.4 | 2.03 | 2.92 | 0.11 | - |
| no vsync, main thread | build | 1 | 319 | 3.0 / 3.8 / 7.0 | 2.04 | 3.18 | 0.21 | 0.08 |

- At vsync no refresh is missed with the HUD (p99 9.2 to 9.3 ms either way).
- **Pass 14 with the HUD is +0.01 ms over the empty pass and with Build mode's catalog +0.10 ms** at the full clock
  (+0.01 and +0.08 at vsync): inside GATE-2's 0.2 ms (at 1080p here; U-03 and U-04 read the same at 2160p). The glass
  copy (the picture at quarter size, two blur passes) is 0.08 ms more on scene frames while a glass panel shows.
- CPU: +0.12 ms a frame for the HUD at the full clock (+0.31 at vsync, where the thread runs slower too), +0.01 to
  +0.07 for Build mode's dock (time stands there: the HUD's data does not change). The HUD is built about 14 times a
  second while the game runs (the clock at 10 Hz and the residents' changes), 0.5 ms a build at 1080p.
- The full-clock rows are marked `overlapped` by the tool (over 300 frames a second): the per-pass own times still
  add up, the frame's GPU time is the busy time.
- The Rust bench page had no interface before this package and its `build` scenario stayed in Live: rows of earlier
  packages are `--hud 0` rows, and their `build` rows are of a running game (now of Build mode, time held, as the
  TS's).

**At 3840 × 2160** (pixel ratio 2, worker, vsync at 60: the GPU's clock low, so only the differences count), the
game's page with `&measure=1`, 6 s each:

| What | pass 14 ms | glass copy ms | build / layout / paint ms a built frame | builds | quads |
|---|---|---|---|---|---|
| The game with its HUD | 1.31 | 0.19 | 0.33 / 0.10 / 0.06 | 19 a second | 209 |
| The planner open over it | 1.73 | 0.18 | 0.60 / 0.12 / 0.11 | 30 a second | 875 |

The planner is a full dialog: +0.42 ms of pass 14 at this clock, as U-05 found for any dialog (gap 30 of `p3-fit.md`);
its build clones the household's residents' views (four here) a build.

**A save with its picture**: 239, 337 and 368 ms from the press on Save to "Game saved" (the state from the
simulation, the picture's frame at 320 × 200, its read-back, the JPEG, the write). One more draw of the lot at
320 × 200 in one frame a save, and the lot's targets sized twice (R-20's job, unchanged). No frame is held: the
picture is drawn in the game's frame before the game's view.

**wasm size** (release, `cargo client-loader`, no `bench`, gzip -9), against `feat/render-rs` 59a9425dc built the same
way in the same target:

| | base raw / gzip | this raw / gzip | change |
|---|---|---|---|
| `client.wasm` | 14,417,385 / 4,912,670 | 14,537,099 / 4,964,900 | **+119.7 KB raw (+0.83 %), +52.2 KB gzip (+1.06 %)** |
| `client-shell.wasm` | 205,343 / 82,379 | 205,343 / 82,379 | 0 |
| `client-ml.wasm` | - | 1,161,030 / 438,733 | not touched |

- Under the 2 % rule. The growth is the planner's screen linked into the release for the first time (U-05 measured
  it at +108.7 KB raw, +48.1 KB gzip on its dev page); the rest of this package is about 4 KB gzip.
- **`client.wasm` stands at 4.96 MB gzip against 1.6's 3.0 MB, and 14.5 MB raw against 9 MB**; **`client-shell.wasm`
  at 82.4 KB gzip against its 80 KB** (it was 73.8 KB at U-03's base: grown by the merges since, not here). Neither
  is settled here (T-05, the owner).

**GPU**: no pass, pipeline or bind group layout added. **Memory**: the save picture's target and read-back buffer
while a picture is taken (R-20's).

## Different from the plan and from today

1. **Not a plan row.** The fixes are wiring in shared files (below); nothing was ported anew.
2. **The planner's data is read from the session at each build** (the residents' views cloned), not kept in a store of
   its own; its `Cmd::Close` only clears `live.planner_open`.
3. **The save's picture makes the save wait** for it (the TS waits at most a second and keeps the old one): here until
   R-20's job answers or gives up (3 s without a frame), or at once with the old picture when the page is hidden.
4. **The leave autosave is the screens'** (`ShellUi::left`), on the page going hidden; `pagehide` itself still only
   asks the simulation for the game.
5. **A bench page shows the interface only when asked** (`hud=1`, `hud=game`); the TS's shows it unless `hud=0`. So
   the other tools' Rust bench pages are as they were.
6. **Settings reach the session with its autosave still off** (the screens autosave): `autosave_minutes` is 0 in what
   the session is handed.

### Changed outside (no row owns files here; the smallest that worked)

- `app/src/main_loop/shell_ui.rs` (U-06's, U-03's, U-04's): the planner, the toasts, the coin, settings to the game,
  the save's picture, the leave autosave, `over_bench`.
- `app/src/main_loop/lot_view/play.rs` (G-10's): the subtitles to the bubbles, `play_settings`, the left button before
  the camera's event, `bubbleTexts` in `__gameStats().session.overlays`, the bench's Build scenario.
- `app/src/main_loop/lot_view.rs`: `save_picture` (field, tick, draw, `request_picture`, given up when hidden),
  `bench_build`. `lot_view/save_picture.rs` (new). `lot_view/voices.rs`, `voices_native.rs` (ML-05's): `take_said`.
  `lot_view/residents.rs`, `main_loop/sound.rs`: `allow(dead_code)` off wasm32. `main_loop.rs`: the shell's screens on
  a bench page that asks, `shell.left`.
- `client-game/src/overlays.rs` (G-12's): the line's most width, its test.
- `client-ui/src/screens/live/mod.rs` (U-03's): `Hud::take_coin`.
- `tools/bench/rs-fit.mjs` (new), `gameplay.mjs` (its end), `loading.mjs` (the Rust client's game-up signal),
  `README.md` (two rows).

## Open points

`render-plan/p3-fit.md` lists every gap. Of this package's own work:

- **The storey in view** is the one thing that keeps "a saved game plays" from holding as a player meets it: the save
  opens on the storey its first resident is on.
- The planner was checked with one edit (a block added); drags, resizes, goals and wishes are U-05's dev-page checks
  (`rs-planner.mjs`), not run again over the game. It is built about 30 times a second while open over a running
  game.
- The save's picture is a little darker than the TS's of the same view.
- A toast with buttons (idea toasts) is not handed to the screens (they have no such toast).
- `rs-fit.mjs` waits 0.7 s after a tab or a menu comes in before pressing a mirrored button: the mirror follows the
  screens at 10 Hz, and a press at once lands where the element was (seen: a press meant for a tip's button started a
  wall on the lawn).
- Not run: Firefox, Safari, a screen reader, touch; `create.mjs`, `check.mjs`, `room.mjs`, `land.mjs` on `/rs/`.

## How to check again

```
cargo test -p client-game overlays            # the line wraps in its bubble
cargo client-loader --bench                   # or --dev --bench
PLAYWRIGHT=<path to playwright/index.mjs> bun tools/bench/rs-fit.mjs --port <free> [--thread main] [--out <dir>]
PLAYWRIGHT=… bun tools/bench/gameplay.mjs --client rs --runs 1 --secs 60 --reads 20,45 --port <free>
PLAYWRIGHT=… bun tools/bench/loading.mjs --client rs --runs 3 --back --port <free>
PLAYWRIGHT=… bun tools/bench/render.mjs --client rs --presets medium --scenarios orbit-day,build --hud 1 --port <free>
PLAYWRIGHT=… bun tools/bench/render.mjs --client rs --presets medium --scenarios orbit-day,build --hud 1 --throughput --extra thread=main --port <free>
```
