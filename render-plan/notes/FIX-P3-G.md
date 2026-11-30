# FIX-P3-G The HUD and looks: speech bubble, Settings > Voices, the panel's needs, the loaded storey, a blanket

Branch `p3fix/hud-looks` (worktree `idyll-lives-worktrees/p3fix-hud-looks`), from `feat/render-rs` bd550f556.
Open points 1, 4 and 5 of `render-plan/p3-check.md` ("Still open"). M3 Pro, Chromium headless on the real GPU, the
dev bench build (`cargo client-loader --dev --bench`), other agents' builds on the machine meanwhile.

**Result: accepted.** Three were real Rust-side faults and are fixed (Voices page, needs, blanket; plus a kit fault
found on the way: a button lost its words after being busy). Two were found to match the TS already, shown by fresh
TS/RS pairs: the bubble's layer order (the TS draws its HUD **over** the bubbles too) and the opening storey after a
Load (both follow the selected resident's storey; the p3b run's Finn was downstairs, the TS's upstairs).

Pictures and logs (git-ignored): `bench-results/p3g/` — `ts/` (the TS through `ts-fit.mjs`, copied from
`rs-p3b` with this tree's port), `rs-worker/` and `rs-main/` (`rs-fit.mjs` on the final build), `sheet/` (pairs:
`2-panel`, `2-panel-crop`, `2-blanket`, `4-loaded`, `5-settings`, `7-subtitle`, `7-subtitle-top`, `voices-steps`,
`rs-follow-walking`). `rs-fit.mjs`: **46 of 46 on the worker and 46 of 46 on the main thread** (final build).

## 1. Speech bubble under the HUD; the follow framing

**Cause: none on the Rust side.** The TS's bubbles are in `.world-overlay` inside `.game-layer` (`position: fixed`,
no z-index, first in `App.svelte`); the HUD is `.hud-root` (`position: absolute`, no z-index) in `GameView`, later in
the document, so it paints over the bubbles. The check's statement ("the TS draws bubbles over its HUD") does not
hold: in `rs-p3b/shots/ts/7-subtitle.png` the place pill already lies over the bubble's top edge, and in this run's TS
picture (`sheet/7-subtitle-top.png`, left) the bubble sits half under the clock and the pill, exactly as the Rust
one (right). The Rust client builds the bubbles before the HUD (`shell_ui.rs`): the same order. Not changed.

The follow is the TS's line for line: `PlayCamera::steer` (0.5 s easing, `keep_up` with `FOLLOW_GAP` 1.2 m, the
target's height left on the ground) against `PlayCanvasRenderer.steerCamera` / `cameraRig.keepUp`; the closest zoom is
6 m on both (`RADIUS_LIMITS`). Measured on the Rust client (`/tmp` probe, the fit's steps: followed at 6 m, beta 0.74,
the line said, the speaker sent walking across the lot): the head stays on screen, y 182 to 334 of 900, x 593 to 1019
of 1600, the bubble at y 122 to 170 (`sheet/rs-follow-walking.png`). The p3b picture's speaker had walked into the
house; this run's TS speaker likewise stands with the head high (y ~ 230) and its bubble under the clock. Not changed.

## 2. Settings > Voices: the voice model, "Hear a sample", "Speed test"

**Cause:** never ported. **Fix:** the two rows as `SettingsPanel.svelte` has them, under Voice volume:
- **Voice model**: hint as `modelStatus` (Downloading… n %, Couldn't load the voice: why, Supertone's Supertonic 3 on
  the graphics card / processor, or what would download: about 103 MB, the Rust pack's `voice_files` sizes, where the
  TS says 133 MB for its ONNX build); control `Busy` "Downloading the voices" with the percentage while loading, else
  Ready / Failed / Not loaded (`role=status`, the TS's `<output>`). The "No WebGPU here" lines are left out (WebGPU
  only by plan).
- **Try the voices**: hint as `benchText` (Testing…, or "On the graphics card: 0.1 s per line, 26.8× real time,
  smooth", `benchVerdict`'s thresholds); "Hear a sample" (a woman's line then a man's, `voice_for(n, sex)`, played on
  the voices' bus) and "Speed test" (warm-up "Ready.", then the TS's three lines in Arlo's voice M1; median line time
  and real-time factor, the worst frame gap meanwhile; kept in `littlelives.voiceBench`, read back only for this
  model id and core count, as `readBench`).

How: `client_ui::screens::shell` `VoiceTry` (the app fills it each frame while Settings is open or the test runs) and
`Ask::VoiceSample` / `Ask::VoiceSpeedTest`; `lot_view/voices.rs` `tryout`, `hear_sample`, `speed_test` over the same
ML hub the director uses (made on demand, so it works from the menu too); `client_ml::service::web::synthesize_on`
(PageEnv's wait, now public, pumped every 25 ms). The director's `take_clips` now takes only its own jobs, so a sample
asked during a game is not swallowed. The test's frames are the client's own (thread-agnostic: no `window` in the
worker); storage through `Prefs::local` (the shell's localStorage mirror).
Measured: worker and main thread both (probe): sample plays (`__osw.mix().speaking` 1), speed test 0.10 to 0.11 s a
line, 24 to 27× real time, worst frame 17.4 to 26.2 ms, "smooth", stored. Pair: `sheet/5-settings.png`,
`sheet/voices-steps.png`.

**Found on the way, fixed (shared kit, `kit/widgets.rs`):** a button that had been busy lost its words (36 px wide,
empty) once the spinner went: its children were auto-keyed, so the label took the node the spinner's ring had, which
keeps a hidden filler child (`Tree::fill`, the taffy 0.15 workaround) and so is laid out as a container, never
measured. The button's icon and label now have their own keys. Test: `the_voices_page_shows_the_model_...` toggles
busy and checks both buttons whole. The underlying kit rule (a node that once had children is never a measured leaf
again) still holds for other auto-keyed sequences: see open points.

Also: the settings row's control column did not keep its width beside a long hint (`.control` is `flex: none` in
`SettingRow.svelte`); it is `fixed()` now (`settings.rs` `row`).

## 3. The panel's needs: 4 columns

`sim_panel.rs` `needs`: `grid(4)`, gaps 7 px rows / 10 px columns, labels 10.5 px weight 550 in the muted ink, cut
with an ellipsis ("Surrou…"), as `.needs` / `.need-label`. The panel (Finn, 2-panel): 477 px tall before, **410 px
now, the TS's 388** (`sheet/2-panel-crop.png`). The 22 px left are spread over line heights (the chips' rows 26 px
against 24, the needs' rows 30 against 27, the hint's lines), not the layout: left open.

## 4. A loaded game's storey

**Cause: none on the Rust side; the saves differed.** Neither client stores the storey in a save. The TS's
`game.reset()` keeps `storey`, and both then follow the selected resident's storey (`followStorey` /
`follow_storey`, the first of the household). In the p3b run the Rust save had Finn eating ice cream in the
ground-floor kitchen (so Ground), the TS's had him in the shower upstairs (so Floor 1). Checked on the Rust client:
saved on Ground (PageDown first) with Finn upstairs, Load: **Floor 1 at +500 ms**, held at +8 s. This run's pair
(`sheet/4-loaded.png`) again has Finn downstairs on the Rust side (Ground) and upstairs on the TS's (Floor 1).
Not changed.

## 5. The white blanket

**Cause:** `client_render::residents::View::file_colour` answered `None` always, so every sleeper's quilt took
`QUILT_COLOUR` (#E7E0D4, cream) instead of its bed's bedding colour from the model file (the TS's `fileColour`:
the file's material diffuse, `baseColorFactor` gamma'd). Every quilt on a bed whose bedding colour is the file's own was
cream (the shipped beds' bedding materials: bedSingle sage, bedDouble blue, bedBunk teal, bedCanopy rust, kidsBed
yellow, …); a colour the player gave a bed's bedding was right. The other tinted thing of the kind, the sofa
sleeper's blanket, does not ask for a bed's colour. **Fix:** `client_render::residents::file_colour(bytes, material)` (the glb's JSON alone, no mesh
decode) and a `ColourFinder` on the view, which the lot view's `Life::start` gives: the model key's file (the
build's copy) fetched, its material read. Test `a_beds_file_gives_its_bedding_colour` (bedSingle: #9CAE8B). The
Floor 1 bed slept in is sage on both now (`sheet/2-blanket.png`, both thread modes).

## Shared code touched (smallest changes)

`client-ui` `kit/widgets.rs` (button children keyed), `screens/shell/{mod,settings,tests}.rs`, `screens/live/
sim_panel.rs`; `client-render` `residents.rs` (+ test); `client-ml` `service/web.rs` (`synthesize_on` public, PageEnv
uses it); `client` `lot_view/{voices,voices_native,residents}.rs`, `lot_view.rs` (exports), `shell_ui.rs` (asks, the
page's state). Clippy clean (native and wasm32) on the four crates; `client-ui`, `client-ml`, the new render test
pass; `cargo build --target wasm32` via `client-loader`.

## Second pass (re-dispatched on feat/render-rs c554ca24e, after FIX-P3-E and F)

Items 1, 2, 4 and 5 as above (re-read: the TS's `.hud-root` comes after the fixed `.game-layer` with no z-index, so
its HUD paints over the bubbles; `game/bubbles.ts` does not keep a bubble below the HUD; `keepUp`/`FOLLOW_GAP` and
`steerCamera` match `PlayCamera::steer` line for line). This run's `7-subtitle` again has the bubble under the clock
and the place pill on both clients. Item 3's leftover 22 px is now fixed at the root.

**Cause of the 22 px:** the kit's text lines were 1.4 × the size (`text::Style::new`, since U-01), where the TS's are
CSS `line-height: normal` unless a rule says otherwise: for Inter Variable (hhea 1984 / -494 / gap 0 of 2048) Chrome on
a Mac makes that the ascent and the descent each rounded, about 1.21 × the size. Counted: chips 11 px: 14 + 6 + 4 gap =
24 (TS) against 15.4 + 6 + 4 = 26 (rs); needs 10.5 px: 13 + 3 + 5 + 7 = 28 against 30. **Fix:** `Style.line` 0 means
`normal` and is the default (`Text::line_height`, used for the shaping, the baseline, an empty text and the field's
line); the TS's own rules where they touch rs text: the speech bubble 1.3 and the room tags 1.25
(`client-game` `overlays.rs`), the household strip's card text 1.25 (`strip.rs`). Measured (`bench-results/p3g2/`,
`2-panel`, against `rs-p3b/shots/ts`): **the panel 392 px, the TS's 389** (410 before); the strip's cards 72 against
74 (78 before). Menu card (without the TS's dev-only "Inspect models" row) now within a few px of the TS's.

**Shared code (whole UI):** every rs text without its own line height is now about 14 % shorter a line, as the TS's.
Screens other agents measure against the TS (menu, settings, planner, build catalog, loading) change height; I looked
at the menu, Settings, the panel, the strip and the bubble only. A test pinned 13 px × 1.4: now 16 (`layout/mod.rs`).

Checks: `cargo test -p client-ui -p client-game` (M1) pass; clippy native and wasm32 on client-ui, client-game,
client clean; `cargo client-loader --dev --bench` built; **rs-fit.mjs 46 of 46 on the worker and 46 of 46 on the main
thread** (Chromium WebGPU, port 5731).

## Open points

- The TS's other per-element line heights (top bar 1.1, planner week grid 1.2, item hover card 1.35, …) are not
  carried over; those texts now take `normal` where they had 1.4. Each page's pair should be looked at by its owner.
- The strip's cards are 2 px shorter than the TS's (the day's bar area, not the text).
- Kit: a node that once had children keeps a filler and is never measured as a leaf again; the button is fixed, any
  other auto-keyed sequence where a container gives way to a text would show an empty label the same way. A root fix
  in `Build::node` (a fresh node when a container becomes a labelled leaf) was not made here (shared code, other
  agents).
- Seen, not this package's: the Rust strip says "Visiting Mapelfield Fir…" for Finn on his own lot where the TS says
  "Home" (`where_` reads `visiting` as the TS's does; why it is
  set was not looked into); the sims of the two runs diverge after the
  fit's orders, which is why the pairs' residents differ.
- The TS bubble in `ts-fit` has an icon (its `say` passes a key); the Rust `__voices.say` passes none: a hook
  difference, not the game's.
