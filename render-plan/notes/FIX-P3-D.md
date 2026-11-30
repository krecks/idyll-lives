# FIX-P3-D Continue after Save and quit, and fixed-step playback for `steps.mjs`

Branch `p3fix/continue-steps` (worktree `idyll-lives-worktrees/p3fix-continue-steps`), from `feat/render-rs` c675de4af.
Two of P3-CHECK's findings: Continue after Save and quit took 6.1 s against the TS's 2.4 s (`p3-check.md` 5), and
`steps.mjs` measured nothing on the Rust client (`p3-check.md` 6, P3-FIT gap 5). Measured on the M3 Pro, Chromium 1248
headless on the real GPU, release bench build (`cargo client-loader --bench`), my own dev server on port 5781; other
agents were building and running browsers, so the two builds were measured in turn (A the base, B this branch, each
`web/.rs` kept aside and copied in before its run) and the minimum taken.

**Result: accepted.** Continue after Save and quit **6,382 → 215 ms** (TS 2,374); `steps.mjs` loads the state, runs
600 fixed steps of 1 tick and counts the real frames; `home:24` repeats to the hash, `centre:60` repeats to the mean
(two hashes, below).

## 1. Continue after Save and quit

Where the time went (temporary marks in the lot view and the screens, ms from the click, one run with the machine
busy, Continue again): the save opened 34, the content fetched and merged 97, the manifests 201, the sky 206, **the
simulation started on the save and its first world in 3,160** (the sim worker's `Game::from_save` and the world's
meshes), **the home's build 4,525** (the street, the house, the things' models fetched and read, the maps), the lot
made on the GPU 10, its first picture 364, the loading screen gone 51 later: 8,116 in all. The pipelines are made once
in the page (kept in `Client.pipelines`), so they cost nothing here; the first-frame cost is the lot's GPU side.

Every one of those steps is done again because quitting drops the whole lot view (`ShellUi::quit`: `*lot = None`).
What the TS keeps warm is not a cache of these but the game itself: its host keeps the renderer, and `App.svelte`
**prepares the latest save behind the main menu** (`host.prepare({ kind: 'load', saveId: latest.id }, …, false)`
500 ms after the menu shows), so Continue only shows the session already built (its 2.4 s is the warm-up of that
session's look, put off until it is started). `loading.mjs --back` waits 15 s on the menu for exactly that.

The Rust client now does the same (`shell_ui.rs` `prepare`, `lot_of`, `playing_from`, `unprepare`; `LotView.hidden`):

- On the menu, 500 ms after it shows (`PREPARE_AFTER_MS`, the TS's), the latest playable save is opened and its lot view
  started **hidden**: the simulation loads it (paused, as every start is until the session shows it), the world comes,
  the home is built and made on the GPU, the residents' set is built. A hidden lot view stops its frame once the lot is
  made (no session frame, so no reveal, no sound, no voices, no camera), takes no pointer, wheel or key input, answers
  no session hook, and draws nothing (`draw_top` has no camera yet); the screens leave it out of everything they do with
  the game (its loading bar, holds, autosaves, refusals).
- Continue on that save (`Ask::Open` with the prepared id) unhides it and goes through the loading screen as before;
  with the lot already made the screen goes after its two frames. The autosave slot, the household and `Playing` are
  taken as when a save is opened (`playing_from`, shared with `Done::Opened`).
- It is let go (and prepared again when the menu still shows) when the latest save is another or newer (Save and quit
  writes the slot again, an import, a delete), when Settings are applied on the menu (it was built with the old ones),
  and when another save is opened (Load game). A save that fails to start behind the menu is not tried again; Continue
  then opens it the old way and shows why.
- A Continue clicked while the prepared lot is still building takes it as it is (the loading screen stays until it is
  done), so even a quick Continue after quitting starts from what was done meanwhile.

Measures, `loading.mjs --client rs --runs 1 --back`, three A/B pairs in turn (ms):

| | A (feat/render-rs) | B (this branch) |
|---|---|---|
| **Continue again (after Save and quit)** | 6,480 / 6,578 / 6,382 (min **6,382**) | 215 / 316 / 221 (min **215**) |
| Continue to the game (first, right after the import) | 7,492 / 6,812 / 7,187 | 6,390 / 6,079 / 6,192 |
| boot | 537 / 546 / 529 | 631 / 506 / 524 |
| long tasks after entry / back / continue | none | none |

The TS's own row (P3-CHECK, same tool, `--runs 3` median): 2,374 ms. The first Continue is the import followed 500 ms
later by the click, before anything is prepared: it is the old path (the gap between A and B there is the machine).

## 2. Fixed-step playback (`__bench.load`, `step`, `run`)

`steps.mjs` opens `/rs/?debug&hud=0&quality=medium` (the game's page, the menu) and calls `__bench.load(state)`, then
`__bench.run(600, { ticks: 1, pose })`. Before, `load` only kept the state's text and `run` drew the menu's 4 draws at
the display's clock. Now (`bench/mod.rs`, `main_loop.rs`):

- **`load(state)`** starts the state as Continue starts a save (`ShellUi::start_state`: the loading screen, then the
  game; on a `?bench=` page with no screens the lot view is started in place). It answers once the game is up (its
  first picture shown, the loading screen gone: `upMs`) and, unless `settle: false`, after its streaming and builds and
  three frames (`settledMs`). A loaded game stands still (the simulation paced, its clock stopped) until stepped, so a
  run starts from the state as saved; `step(null)` lets it run in real time again.
- **`step(ticks)` / `run`**: the simulation is paced (`SimBridge::pace`, the worker's `frame_paced`; super speed in
  quiet hours off). In a run's counted frames each frame first asks the simulation for its ticks
  (`SimBridge::advance`) and is drawn once they ran, at the clock their time gives: `from + ⌊tick · 1000 / tps⌋`, `from`
  a whole second at least a second past the frames before (the renderer's budgeted jobs keep their slots on phases of
  the clock). The game's frame and the renderer take that clock (`Renderer.fixed`; the pacer keeps the refresh's time
  and its cap is not applied to these frames). The next frame's ticks are asked for as soon as a frame is drawn (the
  game has read its snapshot), so a frame comes every refresh.
- At a run's start, as `restartPlayback` does: the game at the run's `speed` (1), the bench's freeze let go at once,
  the residents', the things' and the birds' clocks from 0 (`restart_clock`, all already ported), and the playback's
  dice (`bench::dice`, the TS's `mulberry32(1)`) for what the birds and the director draw by chance.
- A run's pose `{ over, radius }` is `benchTime.ts` `poseOf`'s: the opening angle and tilt (`DEFAULT_ORBIT.beta`), over
  the home or **the town's centre** (`orbit.town`, the TS's `townCentre=1`, which the lot view's orbit now honours).
- `run` reports the ticks the simulation ran (it said 0).

`steps.mjs --client rs --state village --poses home:24,centre:60 --runs 2`:

| | home:24 draws (min–max), hash | centre:60 draws (min–max), hash | load up / settled | 600 frames in | minute after |
|---|---|---|---|---|---|
| before | 4, 390176c5 | 4, 390176c5 | 0.0 / 0.1 s (nothing loaded) | 10.0 s (real time) | null |
| after | 3,194.6 (3,133–4,180), **6163f293 both runs** | 4,165.9 / 4,165.7 (4,091–5,548), def60fa7 / fdc78653 | 6.0–6.2 / 6.9–7.1 s | 10.3–10.4 s | 1083 (600 ticks: 8 game minutes from 1075) |

`rs-hooks.mjs` 36 of 36 (18 a thread, worker and main) with its run check made as `steps.mjs` runs (a warm-up run, then the state
loaded again before each of two runs; same hash and 60 ticks each): before, it compared two runs of the menu.

## Shared code touched

- `crates/client/render/src/frame.rs`: `Renderer.fixed` (None everywhere but a bench run's counted frames): the frame's
  clock, the pacer's cap skipped for those frames. Three lines.
- `crates/client/app`: `bench/mod.rs`, `main_loop.rs`, `main_loop/shell_ui.rs`, `main_loop/lot_view.rs` (`hidden`,
  `with_bridge`, the orbit's `town`, `dice`), `lot_view/play.rs` (`set_speed`, `restart_clocks`, hooks skipped while
  hidden), `lot_view/residents.rs` (`Life::restart_clock`). `LotView::start_with` takes `Option<Opened>` with the save.
- `tools/bench/rs-hooks.mjs`: the run check (above).

## Checks

`tools/bench/rs-fit.mjs` **46 of 46 in the worker and 46 of 46 on the main thread** on the final build; `rs-hooks.mjs`
all passed both threads; `loading.mjs` and `steps.mjs` as above, all in Chrome's WebGPU with no validation message or
page error. `cargo clippy -p client -p client-render --target wasm32-unknown-unknown` clean with and without `bench`;
`cargo test -p client-render --lib frame` 16 passed; the files that were rustfmt-clean are still.

## Open points

- **`centre:60` does not repeat to the hash.** Of 600 frames, the runs give one of two hashes (def60fa7, fdc78653,
  each seen in more than one build): a part drawn at about 30 a second (about 40 draws) starts one frame later in one
  of them, the means differ by 0.2 draws (0.005 %). `home:24` repeats exactly (and `rs-hooks.mjs`' home runs). Not
  found: the residents', things' and birds' clocks, the dice and the budget's phase are all restarted or aligned; what
  is left is likely a rate-held mover (the sun map's moving casters or a car's settle) whose last draw comes from the
  settle frames. Compare centre rows by their means until it is found.
- 600 frames take 10.3 s against the TS's 4.3 to 5.6: a counted frame still waits for a refresh of the worker's
  `requestAnimationFrame` (one a frame at the headless page's 60 Hz); the TS draws its frames on demand, off the
  refresh. Drawing off the refresh (a message loop) would need the client's frame driven by something other than the
  frame callback.
- `step(null)` does not set super speed in quiet hours back (the TS sets the setting's value); a new `load` takes the
  settings again. Marked `shortcut:` in `step_frame`.
- The rows are not comparable to the TS's (`steps.mjs` says so: compare a client with itself): the TS's poses count
  768.4 / 720 draws, the Rust client's 3,195 / 4,166; why they differ so was not looked into here.
- A game prepared behind the menu holds the sim worker; the first Continue right after an import (as `loading.mjs`
  does) still pays the whole start (6.1 to 6.4 s), as the TS's New-game entry does its own.
