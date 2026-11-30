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
