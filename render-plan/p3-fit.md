# P3 fit: a saved game plays from Continue, and what is still missing

Milestone P3 (RUST-PLAN.md 8.1): "A saved game plays from Continue: session, HUD, Build mode, saves, settings, sound,
voices." Checked end to end by P3-FIT on `p3/fit` (from `feat/render-rs` 59a9425dc, every P3 package merged), 2026-11-30,
M3 Pro, Chromium 1248 headless on the real GPU (Playwright 1.64.1), release bench build (`cargo client-loader --bench`).
How it was done, what was fixed on the way and the measures: `render-plan/notes/P3-FIT.md`.

## What holds

`tools/bench/rs-fit.mjs` goes through it in one page as a player does, through the ARIA mirror with the real mouse and
keyboard: **46 of 46 checks with the client in its worker and 46 of 46 on the main thread**.

| Part | Checked |
|---|---|
| Continue | A save the **TS client** wrote (`__osw.save`) is offered by the Rust client's menu (its picture, household, day and clock); Continue goes through the loading screen to the game: `.hud-root` up, `.loading` gone |
| Session | The clock runs; a speed key moves `.speeds button[aria-pressed]`; Space holds time; Escape's ladder closes what is open and nothing else |
| HUD | The top bar, the household's cards, a resident's panel; **the planner over the game** (it was not opened by anything before): a block put on the week reaches the simulation |
| Build mode | On the ground storey: a thing bought from the catalog where its ghost fits (the money goes), picked up and put down elsewhere, a wall run dragged (the camera standing still), its faces painted, Undo; what the simulation refuses told in a toast |
| Saves | The game autosaves as the page is left; Save game writes a slot **with its own picture**; Export downloads it; the file imports again (checked by the simulation); Load opens it and the game goes on with what was built |
| Settings | Changed over the game, stored at once and **applied to the game being played**: the 24-hour clock in the HUD, the master volume in the mixer, the voices switched on |
| Sound | The mixer runs in the worklet, the world's sounds play (loops, steps, cars), no bad record |
| Voices | Switched on in Settings, the speech loads in the ML worker; one of the household walked onto the lawn says a line: the clip on the voices' bus, their mouth through its shapes (lip-sync), **the line in their speech bubble** (the subtitle), gone when the line ends |
| And back | The TS client's Continue opens the Rust client's save, with what the Rust client built |

The tools named for P3, against `/rs/` with their selectors unchanged:

| Tool | Result |
|---|---|
| `gameplay.mjs --client rs` (steady-play steps) | **Passes**: the game up by `.hud-root` with `.loading` gone, the steady window sampled every second, the collected reads (the speed from `.speeds button[aria-pressed]`, paused with `0`, `__osw`, `__gameStats`, `__memCensus`, the speed set back). Its entry is the village save imported and continued, not New game (below). The tool did not end on the Rust client (its file server kept the process alive): fixed |
| `loading.mjs --client rs --back` | **Passes**: boot to the menu, a save imported, Continue to the game, Save and quit, Continue, Quit without saving; no long task in any stretch. The rows New game feeds (world, layout, town, portraits, home) are not taken (below) |
| `create.mjs` (Build steps) | **Not run: cannot be met in P3.** `create.mjs` has no step in Build mode: its "Build" steps are New game's step 3 ("Build the town", "Build again", build-up, the town editor), reached through the menu's New game and steps 1 and 2. The Rust client has no New game (the menu's entry is shown disabled): U-07's screens on G-13/G-14, milestone P4. Build mode itself is covered by `rs-fit.mjs`, `rs-buildui.mjs`, `rs-buildmode.mjs` and `room.mjs --client rs` |
| `render.mjs --client rs --hud 1` | Returns rows with the HUD now (the Rust bench page had no interface at all). Medium, 1920 × 1080, orbit by day: no refresh missed (p99 9.2 ms with the HUD, 9.3 without); at the full clock the HUD is +0.01 ms of pass 14, +0.08 ms of glass copy and +0.12 ms of CPU a frame, Build mode's catalog +0.10 ms of pass 14 |

## Remaining gaps

Each with where it belongs. "P3" marks what a player of a continued game meets; the rest are differences from the TS
client that do not stop play. † : seen in this package's own runs, pictures or reading of the code; the others are
carried over from the packages' notes (`render-plan/notes/<id>.md`) and were not checked again.

### The picture under the game

| # | Gap | Owner |
|---|---|---|
| 1 † | **P3. Only the ground storey is drawn.** The session keeps and follows the storey in view (`__osw.session().storey`; `storeyDrawn` stays 0) and the top bar names it, but the lot view draws the ground storey whatever it is. The village save opens on "Floor 1" (its first resident is upstairs): the picture is the ground floor, residents upstairs are not seen (nor their bubbles, nor their mouths), a click picks ground-floor things, and Build mode edits the storey the session has, unseen. PageDown brings the session to the ground storey, where everything agrees (`rs-fit.mjs` does that before Build mode, and walks a resident out before the voices). Needs the house's upper storeys and basement (`StoreyBuild`, built and tested in `client-scene`), the contents, lights, rooms, residents, picks and Build previews by storey | S-01 / R-21 / R-05 (P1's open point), then G-10's `Effect::Storey` |
| 2 | Food and dishes are not picked by a click (`Seen::pick` gives no item); a building's card by a click on a street house in the lot view (`Seen::building_at`) | R-11 / R-18 |
| 3 | Doors and gates make no sound (the renderer keeps no list of leaves that opened or shut) | AU-03 with S-02/R-06 |
| 4 | A state page's `?hour=` light (`room.mjs --client rs` at dusk is lit as by day) | D-01 |

### Session

| # | Gap | Owner |
|---|---|---|
| 5 | Fixed-step playback (`__bench.step`, `run`): `steps.mjs`' hashes on the Rust client are of a game running free | G-10 with the renderer's fixed clock |
| 6 † | Two savers side by side: on the game's page the screens autosave on their own timer and the session's autosave is off (so nothing is written twice). `pagehide` still only asks the simulation for the game (nothing written); the leave autosave runs when the page goes hidden | G-10 / U-06 (fold `ShellUi`'s saver into `Session::save`) |
| 7 | The camera's own watching does not start while the game is paused and nothing moves (no frame comes to start it) | G-12 |
| 8 | `check.mjs` on `/rs/`: needs `__sims`, `__content`, `__renderer.*`, `__places`, `__lookInside` | D-02 |
| 9 | `move_in`, the residents' looks from their seeds, the staff's rows | G-06 (P4) |
| 10 | Debug reports (F8), "Paste a state" | D-02 |

### HUD

| # | Gap | Owner |
|---|---|---|
| 11 † | No portraits: a face is initials on a disc (the household's cards, the panel, the planner's buttons) | R-20's atlas into U-03/U-05 |
| 12 | The town map's wheel zoom; the town tags' hover reveal; a building's flats and who is inside on its card; the pin's head count; the narrow (780 px) top bar | U-03 (the kit gives an element no wheel delta or pointer position) |
| 13 | The social menu by a click on another resident was not reached in a browser check (nobody but the household stood on the drawn lot) | U-03 / G-10 |
| 14 † | The planner: idea toasts (`ideaToasts.ts`: a toast with buttons has no screen); a start time is typed, an item for a goal is found by search, a preset asks inline (U-05's differences) | U-05 |
| 15 | The stream pill is built and fed by nothing | R-17 / G-10 |
| 16 † | Speech bubbles are drawn under the HUD's panels and have no tail | G-12 |

### Build mode

| # | Gap | Owner |
|---|---|---|
| 17 | A colour of the player's own (no colour input in the kit); the colour studio's "At rest / In use" and wheel zoom | U-02 / R-20 |
| 18 | Blueprints have no picture; "No room left in this browser" is not told | U-04 with R-20's thumbnail job (now on the game's device: `lot_view/save_picture.rs`) |
| 19 | The Land tab has no palette (Undo and Redo only) and the lot view no land host | U-07 / G-12 |
| 20 | The look cards' pictures are one-colour layers; the category row clips instead of scrolling | U-04 |

### Saves and settings

| # | Gap | Owner |
|---|---|---|
| 21 † | New game (and so `create.mjs`, `loading.mjs`' New game rows, `gameplay.mjs`' own entry) | P4 (U-07, G-13, G-14) |
| 22 † | The save's picture is a little darker than the TS's of the same view (R-20's thumbnail chain) | R-20 |
| 23 † | The menu's still is never kept by the Rust client (`keep_still` has no caller), so the menu shows one only if the TS client kept it | G-14 |
| 24 † | Settings: the graphics preset and Shading apply at the next load ("Next load"), not live. (Since ported, `port/settings-parity`: "This game" (lifespan, moving), "Game state", the voices' and the model's status, sample, speed-test and device-test buttons; the device test runs on its own when the model's lines are chosen, `lot_view/llm_try.rs`.) | U-06 / G-10 (`renderer.configure`) |
| 25 | Crash kinds: "frames failing" has no source; a client that stops without an error is not noticed (no heartbeat); the crash save on the main thread (`?thread=main`) cannot be checked | U-06 / A-02 |

### Sound and voices

| # | Gap | Owner |
|---|---|---|
| 26 | The world's mix was not compared with the TS's by ear; nothing before a gesture is unit-tested only (Playwright pages are always activated) | AU-03 |
| 27 | A face was not judged in a picture: lip-sync is checked by the mouth's segment moving (`rs-fit.mjs`, `rs-voices.mjs`) | ML-05 |
| 28 | The settings' voice preview and the creator's voice sample | U-06 / U-07 |

### Budgets

| # | Gap | Owner |
|---|---|---|
| 29 † | **`client.wasm` is over section 1.6's budget**: 4.96 MB gzip against 3.0, 14.5 MB raw against 9 (this package: +52 KB gzip, the planner's screen now in the release). The interface's stack and the screens are the growth (GATE-2 covered 786 KB of it). **`client-shell.wasm` is over its own too**: 82.4 KB gzip against 80 (73.8 at U-03's base) | T-05 / the owner |
| 30 | Pass 14 with a full dialog (the pause menu's glass scrim, the planner) is over GATE-2's 0.2 ms at 2160p: 0.5 to 1.0 ms over the empty pass in interface-only frames (U-05, U-06). The HUD and Build mode's dock over a running game are within it | U-02 (the modal's scrim and shadow) |

### Not run

Firefox, Safari, a screen reader, a real IME, touch: by no package of P3.
