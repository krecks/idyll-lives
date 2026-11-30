# FIX-P3-C: speech bubbles, HUD faces, Undo and Redo, the menu's picture

Branch `p3fix/bubbles-faces` (worktree `idyll-lives-worktrees/p3fix-bubbles-faces`), from `feat/render-rs` c675de4af.
2026-11-30, M3 Pro, Chromium 1248 headless on the real GPU (Playwright 1.64.1). This worktree's own Vite on port 5937.
Pictures: `bench-results/fix-p3-c/sheet/` (TS from `bench-results/rs-p3/shots/ts` of P3-FIT beside this branch's
`rs-fit.mjs` shots), `bench-results/fix-p3-c/fit/`, `fit-main/`.

## What was fixed

| Gap (`p3-fit.md`) | Cause | Fix | Where |
|---|---|---|---|
| **Undo and Redo looked disabled** with something to undo (the tooltip said "Undo the last change") | The kit kept an element's old opacity when a build stopped asking for one: a button disabled once (0.4) stayed at 0.4 when enabled; and an opacity change alone was never placed again. Every disabled-then-enabled widget of the kit had it (buttons, menu items, the dock's actions) | An element that asks for no opacity is drawn whole unless a transition is running on it; an opacity change asks for a placing | `client-ui/src/kit/build.rs`; test `kit::tests::a_button_enabled_again_is_drawn_whole` (fails without either half) |
| 16. **Speech bubbles had no tail** and were cut off at the top of the screen | Not ported (`.bubble-body::after`); a head near the top put the bubble over the edge | The speech tail (the rotated square's lower half, 14 x 7, centred, 10 px over the head to 4 px over it) and a thought's two puffs, as drawings of the kit; the bubble is kept whole on the canvas: moved in from the sides and down from the top by its most size (240 px wide, three lines high); a head off the canvas shows no bubble | `client-game/src/overlays.rs` (`build`, `bubble_tails`, `clamp`); test `a_bubble_has_its_tail_and_stays_whole_on_the_canvas` |
| 11. **HUD faces were initials** | R-20's portraits were on a bench page only | `lot_view/faces.rs` (new): R-20's studio (its own residents' set, loaded off the frame) and `PortraitWork` made the first time a face is shown; each resident's look asked once (again if the atlas let it go), drawn as the budgeted heavy job before the game's view; the atlas is the painter's `PORTRAITS_IMAGE`; the screens are built again when a face comes in. `live::Picture::portrait` (id to uv) feeds `face()` everywhere it is used (the cards, the panel, guests, contacts and relationships, the social menu, the town map's list); the planner's "Whose plan" buttons are the TS's pills with a face (they had names only). Initials until a face is drawn, and for a look drawn from a seed (G-06) | `client-ui/src/screens/live/mod.rs` (`face`, `portrait`, `PORTRAITS_IMAGE`), `planner/mod.rs` (`Data::portrait`, the pills), `app/.../lot_view/faces.rs`, `lot_view.rs`, `lot_view/play.rs`, `shell_ui.rs` |
| **Cards of different widths** | `flex: 0 1 200px` not ported | Each card's basis 200 px (230 the empty home's), shrinking when short of room | `live/strip.rs` |
| **Trait chips grey** | Traits on the hairline, perks on the accent | Traits accent-soft with accent ink, perks `rgba(240,181,74,.18)` with `#b07a14` ink, 11 px, as `SimPanel.svelte` | `live/sim_panel.rs` |
| 23. **No town picture behind the menu** unless the TS client had kept one | Only the kept still was looked for | With none kept, the still shipped with the game (`menu/still.jpg`, "Elmview": the TS's `FIRST_STILL`) is fetched from the site's root | `shell_ui.rs` (`still`) |

## Accepted when

- **`rs-fit.mjs` 46 of 46 in the worker and 46 of 46 on the main thread** (release bench build, `cargo client-loader
  --bench`); also 46 of 46 in the worker on the dev bench build. No WebGPU message, panic or mirror error.
- **Tests**: `cargo test -p client-ui` 76 (1 ignored), `-p client-game --lib overlays` 4; two new tests (above).
  Clippy `-D warnings` clean on `client-ui`, `client-game` (all targets) and `client` (wasm32, with and without
  `bench`); `cargo build --target wasm32-unknown-unknown` of `client` through `cargo client-loader` (release and dev).
- **Looked at in Chrome's WebGPU** (`sheet/`): faces in the cards, the panel and the planner's pills; cards one width;
  chips coloured; Undo and Redo whole after an undo; the line said in a bubble with its tail, whole on screen; the
  menu over Elmview's still with its badge.

## Measures

**Pass 14 at 3840 x 2160** (`rs-hud.mjs --measure`, release bench build, worker, vsync 60: the GPU's clock low, only
differences count; this machine was shared with other agents' builds and browsers):

| Run | window | `hud=0` pass 14 ms | with the HUD | difference | fps (`hud=0` / HUD) |
|---|---|---|---|---|---|
| base c675de4af | 6 s | 0.586 / 0.623 | 0.642 / 0.635 | +0.06 / +0.01 | 60.0 / 59.9, 59.9 / 59.6 |
| this branch | 6 s | 0.827 / 0.738 / 0.652 | 1.113 / 0.629 / 0.972 | +0.29 / -0.11 / +0.32 | 60.0 / 56.5 (three runs alike) |
| this branch | 30 s | 0.594 / 0.795 | 0.692 / 0.969 | +0.10 / +0.17 | 60.0 / 59.0, 60.0 / 58.6 |

- **GATE-2 (<= 0.2 ms over the empty pass): held over the 30 s windows, not in two of three 6 s windows**; the base's
  own runs vary as much. The faces add 4 to 5 image quads (234 quads against 209 counted a longer run in, the bubbles
  and tags among them); build / layout / paint 0.23-0.28 / 0.06-0.08 / 0.04-0.05 ms a built frame, as the base's.
- **The studio's start costs frames once**: the measure's window starts at the game's reveal; the base keeps 60 fps,
  this branch loses about 20 to 35 frames in it (56.5 fps over 9.6 s, 58.6-59.0 over 30.6 s: the same count, so once,
  not steadily). That is the portraits' studio made, its residents' set read and its first batch posed and drawn
  (4 faces) in the first seconds of play. Not taken further here (below).
- **wasm** (player build, `cargo client-loader`, gzip -9), against c675de4af built the same way: `client.wasm`
  14,538,768 / 4,965,347 to 14,795,097 / 5,056,451: **+256 KB raw (+1.76 %), +91 KB gzip (+1.83 %)** (the studio and
  the portraits' job, bench-only until now, are in the player build); `client-shell.wasm` unchanged (82,379 gzip).
- **GPU memory**: the portraits' atlas 14.8 MB and a studio lot (R-20's figures) once a face is shown.

## Different from the TS

1. **A bubble is kept whole on the canvas**; the TS's layer clips it at the edge (the task asked for the clamp). It
   is moved by its most size (240 x 75), so a short line near the top stands a little lower than it needs to.
2. **The speaker is not framed** beyond what the TS does: the TS frames nobody for a line (its follow and the
   director's shots are ported as they are).
3. **Bubbles stay under the HUD's panels**, as the TS's DOM layer is under its HUD.
4. **A face waiting for its portrait shows initials**, the TS a shimmering silhouette.
5. The TS keeps its portraits as encoded images between visits; here the atlas (R-20's choice), drawn again each visit.

## Open points

- The studio's start (above): defer it to an idle moment, or share the lot view's residents' set instead of loading a
  second one (R-20 / the owner).
- **A line said is not cut at three lines** (`line-clamp: 3`): the kit's text has no line limit; a longer line makes a
  taller bubble than the clamp allows for (U-02).
- The TS's portraits show a resident's life stage (Clara's grey hair in the sheet); here the look as stored, so an
  elder's hair is not greyed (the studio's `Look` has no stage: R-20 / G-06).
- Faces of residents whose look is drawn from a seed (the town's) stay initials until G-06 draws their looks.
- The menu's own still is still never kept by the Rust client (no menu scene before New game: G-14); the shipped one
  stands in, as on a TS first visit. The badge's sun disc is whitish where the TS's is golden.
- `rs-fit.mjs`, `rs-hud.mjs`: a tool given `--port` uses whatever answers there; another worktree's Vite on the same
  port made this package's first release runs fail (their code, not this). Use a port no other agent uses.

## Changed outside (shared code, smallest that worked)

- `client-ui/src/kit/build.rs` (U-02's kit): the opacity rule above, two lines.
- `client-ui/src/screens/live/{mod,strip,sim_panel,menus,tabs,town_map}.rs` (U-03): `Picture::portrait`, `face`'s
  callers pass the resident's id; `live/tests.rs`, `town/tests.rs` give `portrait: &|_| None`.
- `client-ui/src/screens/planner/{mod,tests}.rs` (U-05): `Data::portrait`, the pills; `app/.../kit_page.rs` gives none.
- `client-game/src/overlays.rs` (G-12): the tails and the clamp.
- `app/.../shell_ui.rs`, `lot_view.rs`, `lot_view/play.rs`: the faces wired (field, tick, draw, image, rebuild), the
  menu's still fallback. `lot_view/faces.rs` new.
