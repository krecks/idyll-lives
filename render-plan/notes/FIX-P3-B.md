# FIX-P3-B Graphics and Shading without a reload

Branch `p3fix/graphics-live` (worktree `idyll-lives-worktrees/p3fix-graphics-live`), on `feat/render-rs` c675de4af.
P3-FIT's gap 24, first part: "the graphics preset and Shading apply at the next load ('Next load'), not live". The
renderer was built once per page. A changed Graphics preset only took effect after a page reload. Shading was never
read at all: the game page always drew Soft, while the TS default has been Classic since 0.8.0.

**Result: accepted.** Shading applies at once, as in the TS. Graphics applies the next time a game is loaded or
continued, in the same page. That is when the TS applies its `RESTART_KEYS` (`renderer`, `graphics`). A switched page
draws what a page started on that preset draws. The switch adds no hitch and no load time.
`tools/bench/rs-fit.mjs`: **46 of 46** in the worker and **46 of 46** on the main thread. The new
`tools/bench/rs-graphics.mjs` passes in both thread modes, `--to low` and `--to high`.

## What the TS does, and what the Rust client does now

| Setting | TS (`settings.svelte.ts`, `PlayCanvasRenderer.configure`) | Rust client before | Now |
|---|---|---|---|
| Shading | Live: `configure` → `lib.setShading` (`?look=` wins) | Not read: Soft on the game page | Live: `LotView::play_settings` sets the lot's `shading` (`?look=` wins), the scene is drawn again |
| Graphics | `RESTART_KEYS`: the next game started or loaded (`sessionKey` restarts the game screen, which builds the renderer); in game a notice | Next page load only | The next game the screens open (Continue, Load game) takes it in the same page; the notice as before |
| Renderer (backend) | `RESTART_KEYS` | n/a (WebGPU only) | n/a |
| Resolution, frame cap, interface size | Live | Live | unchanged |

Only one row in the Rust settings carries "Next load": Graphics. It now applies at the next load in the same page, not
only after a reload. The in-game notice ("Some changes apply the next time you start or load a game.") had no
accessible node. It is now a `role="status"` box, as the TS's `<p>` can be read.

## How

- **`Renderer::set_quality`** (`client-render/src/frame.rs`): the renderer takes another preset's knobs (its `quality`,
  the gate's hold-still) and draws the scene again. Whether they changed. Test: `another_preset_is_taken_without_a_new_renderer`.
- **`reconfigure`** (`app/src/main_loop.rs`): when the screens open a game (`ShellUi::take_opened`, set at
  `Done::Opened`), the client works out the quality from the stored settings and the URL's overrides. That is
  `quality_of`, now shared with `start_renderer`, so `?quality=`, `?msaa=` and the rest still win. If the pipeline key
  changed (`post::key`: samples, pre-pass, lamp shadows, anisotropy), a new `pipelines::Set` is started in the
  background, as at the page's start. It replaces the old one in `Client::pipelines`.
  - Every lot-dependent target and buffer is built after this, by the new `LotView`. The old one is dropped as the
    game opens: sun map, lamp layers, post chain targets, MSAA targets, plants and grass densities, mirrors, street
    and woods detail.
  - The lot waits for `set.ready()` before it is made, so nothing draws with a set whose key does not match its
    targets.
  - "The old set drawing until the new one is ready": in this flow nothing of the old set is drawn after the switch.
    The old lot is gone, and the loading screen is the screens' own painter with its own pipelines.
  - Medium and High share one key (4 samples, pre-pass, lamp shadows), so Medium ↔ High keeps the set and only the
    knobs change.
  - Console lines: `[client] graphics Medium -> Low: a new pipeline set`, then the set's count, issue time, and
    first-part and full times.
- **`pipelines::Set::progress_cell`**: the set's progress, read after it has been moved into place. Used for that log.
- **Shading** (`lot_view.rs`, `lot_view/play.rs`, `shell_ui.rs`): a game the screens open starts with the setting.
  `play_settings` applies a change and returns whether the picture changed, and the shell then calls
  `gate.scene_changed()`. `?look=` wins in both places (the new `look()`). The bench's and dev pages (`LotView::start`,
  no screens) keep their old default, Soft with no `?look=`, so the bench's pictures and measures do not move.

## Measures

M3 Pro, Chromium 1248 headless on the real GPU, `cargo client-loader --dev --bench`, 1600 × 900, the village save the
TS client wrote (`rs-graphics.mjs`; results in `bench-results/rs-graphics/result-<preset>-<thread>.json`, git-ignored).

| | worker | main thread |
|---|---|---|
| Load game, same preset (Medium): Load to game up | 6.7 – 7.9 s | 7.3 – 8.9 s |
| Load game, Medium → Low | 6.9 – 8.2 s | 6.7 – 6.9 s |
| Load game, Medium → High (set kept) | 6.9 s | 7.4 s |
| Main menu Continue, Low → Medium | 6.9 – 7.5 s | 7.1 – 7.7 s |
| New set on the client's thread (shader modules + every creation issued) | 5.2 – 6.2 ms | 5.0 – 7.2 ms |
| New set ready, warm (Chrome's shader cache has it) | Low 102 pipelines 23 – 34 ms; Medium 125 in 15 – 23 ms | the same |
| New set ready, cold (once, the first Low set this profile ever made) | 1146 ms | – |
| Longest client frame in the load: same preset / switched | 380 – 442 ms / 304 – 385 ms | 393 – 550 ms / 290 – 372 ms |

- **The switch costs no load time.** The set is made in parallel with the content fetch, the simulation's start and
  the lot's build, which take about 7 s. Even the cold 1.1 s set finished inside that. Load times with and without a
  switch overlap.
- **No hitch.** The only long frame in a load is the lot's build frame, with or without a switch. On the thread, the
  switch itself adds 5 – 7 ms to one frame behind the loading screen. The game is not drawn then, so no frame is
  missed in play.
- **Switched = started on that preset.** After the switch, the page was put back on that preset, reloaded and
  continued from the same save. With the camera at the same pose and time held:

  | Preset | Thread | Draws (switched / reloaded) | Picture mean | Pixels over 8 |
  |---|---|---|---|---|
  | Low | worker | 1374 / 1374 | 0.82 – 0.93 | 1.2 – 1.8 % |
  | Low | main | 1372 / 1374 | 1.02 – 1.11 | 1.7 – 2.0 % |
  | High | worker | 3154 / 3156 | 1.30 | 2.3 % |
  | High | main | 3151 / 3156 | 1.03 | 1.1 % |

  All within the agreed ≤ 2 / ≤ 5 %. The residual is the two minutes of game time between the two loads (sun angle,
  residents), not the preset.
- **Shading live:** Classic → Soft over a held game, same pose: mean 29.6, 98 % of pixels over 8. Two shots with
  nothing changed: 0 / 0 %. The pictures: `bench-results/rs-graphics/3-classic-a.png`, `3-soft.png`.
- No WebGPU validation error and no page error in any run (Chrome's WebGPU, both thread modes).

## Checks run

- `cargo test -p client-render --lib frame::` (7, with the new one), `cargo test -p client-ui settings`.
- Clippy clean with `-D warnings`:
  - `--target wasm32-unknown-unknown -p client -p client-render -p client-ui --features client/bench`;
  - `-p client` without bench;
  - `-p client-ui -p client-render --all-targets` natively.
- `cargo build --target wasm32-unknown-unknown -p client` with and without `bench`.
- My hunks are rustfmt-clean. The files around them were not before, and I left them alone.
- `rs-fit.mjs`: 46 / 46 in the worker and on the main thread.
- `rs-graphics.mjs`: all checks pass for worker/main × low/high (`--to high`: the set kept).

## Shared code touched (for the merger)

- `client-render`: `frame.rs`, `Renderer::set_quality` (new, plus a test); `pipelines.rs`, `Set::progress_cell` (new).
- `client-ui`: `screens/shell/settings.rs`, where the restart notice gets `access(Kind::Box, …)` and `role("status")`.
- `client` app: `main_loop.rs` (`quality_of` factored out of `start_renderer`, `reconfigure`, one call after
  `shell.frame`); `main_loop/shell_ui.rs` (`opened` and `take_opened`, and the Shading redraw in `Ask::Settings`);
  `main_loop/lot_view.rs` (`look()`, Shading from the setting for games the screens open); `main_loop/lot_view/play.rs`
  (`play_settings` returns whether the picture changed).
- New tool: `tools/bench/rs-graphics.mjs`.

## Open points

- **The game page now draws Classic by default**: the setting's default, as the TS does. Before, it always drew Soft.
  `rs-fit.mjs`' shots of the game will look different from P3-FIT's (its checks do not compare pictures).
- **Graphics is not applied live in a running game**, on purpose: the TS does not do it either (`RESTART_KEYS` and the
  notice). The parts are there if the owner wants it live:
  - `set_quality`, a new set, and the lot built again;
  - the lot would also have to rebuild its preset-built parts (`Lot::into_parts` keeps the sun map, lamp layers and
    picture targets across rebuilds; those would need making again);
  - the old set would have to keep drawing the old lot until the new set is ready.
- New game has no screens in the Rust client (P4). When it comes, "start a game" must call the same `take_opened` path
  (it is set at `Done::Opened` only).
- The bench and dev pages without the screens (`?bench=`, `?continue`, `?save=`) still default to Soft with no `?look=`.
  The TS draws the setting there. That was left so the bench's measures and reference shots do not move; `?look=` sets
  it.
- `p3-fit.md` row 24 still lists "the graphics preset and Shading apply at the next load". That part is fixed here,
  and the rest of the row (This game, Game state, the device test…) stands. The file was not edited because other P3
  fixes edit it in parallel.
