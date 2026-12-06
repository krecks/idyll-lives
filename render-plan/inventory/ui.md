# Inventory: the interface (Svelte UI → pure Rust)

Scope: `web/src/main.ts`, `web/src/App.svelte`, everything in `web/src/ui/` (80 `.svelte` + 57 `.ts`, 30,717 lines incl.
`theme.css` 422). Paths are relative to `web/src/`. "Pure" = no DOM/Svelte/browser API, ports 1:1 to Rust. Not covered here:
the renderer boundary (`inventory/interface.md`), `game/` (session, menuScene, input), audio, voice/LLM.
Line numbers are from `feat/render-rs` at origin/main v0.9.0.

---

## 0. The facts that shape a Rust UI

- **Data rate.** The sim worker posts a JSON `UiUpdate` every `UI_INTERVAL_MS`=100 ms (`core/sim.worker.ts:22,319`; built by
  `crates/sim-wasm/src/lib.rs:215 ui_update()` → `JSON.parse`). `game/uiUpdates.ts UiMirror.apply` folds the changes in and
  **keeps the object of every unchanged resident/pair/room**, so Svelte keyed `{#each}` and `$derived`s skip them
  (`uiUpdates.ts:1-60`); `session.ts:1301-1340` writes them into `game.*`. So the HUD's reactive state changes ~10 Hz, not per frame.
  In Rust: the sim is in the same wasm (or a worker) — drop JSON, hand typed structs + per-list dirty bits / generation counters.
- **Per frame (rAF) work in the UI is small and imperative**, deliberately outside reactivity: town tags (`town/TownTags.svelte:136-305`),
  the chosen-building pin (`town/ChosenPin.svelte:31-56`), the menus' lot pins (`game/menuScene.ts:419,571-587`), speech bubbles
  and room tags (`game/bubbles.ts`, `game/roomOverlay.ts`, DOM elements positioned per frame, styled in `theme.css:265-422`),
  the town map's camera marker (`TownPanel.svelte:133-138`), held camera keys in New game (`kit/TownStage.svelte:155-181`),
  a held land brush (`land/landStroke.ts`), canvas hover throttled to one per frame (`game/input.ts` `onMove`).
  All write `style.transform`/`visibility` straight to elements (`TownTags.svelte:238`), nothing allocates in steady state.
- **One canvas, HUD on top.** `App.svelte:389` hosts the permanent game canvas (`.game-layer`, engine survives sessions); the HUD
  is `pointer-events:none` with children opting in (`Hud.svelte:56-62`), so clicks fall through to the 3D view. Popups have
  **no backdrop**: the world keeps camera drags while a pie/social menu is open; `kit/popup.ts:21` closes on an outside press
  (capture phase), except presses on the toggle button (`aria-controls`) or the world (closes on click, not drag).
- **Benches drive the DOM.** `tools/bench/{create,gameplay,land,loading,profile}.mjs` use Playwright
  `getByRole('button',{name:/Build the town/})`, `getByRole('radio',{name:'Raise'})`, `getByText('New game')`,
  `locator('.offer .card[data-home] .go')`, `'.street-card [role="switch"][aria-label="One-way"]'`, `'.palette .slider input[type=range]'`,
  `document.querySelectorAll('.speeds button')` (`gameplay.mjs:693`), `document.querySelector('input.code')` (`gameplay.mjs:931`).
  ~40 distinct selectors. A canvas-drawn UI breaks all of them: either keep a DOM/a11y mirror with the same roles/names/classes,
  or move every bench step onto `window.__bench`/`__land` hooks first.
- **No component tests.** Vitest/bun tests cover only the pure `.ts` modules (21 test files import `src/ui/`, §12). Component behaviour
  is covered only by the Playwright benches above and by playing.
- **Lazy chunk.** The in-game HUD (`screens/GameView.svelte` and all below it) is a separate script chunk fetched once the menu is
  up (`App.svelte:44-57,183`); a failed chunk sets `app.newVersion` → "A new version is available / Reload" banner (`App.svelte:445-452`).

---

## 1. Boot, shell and navigation

**main.ts** (27 lines): imports `debug/capture` first (error capture for reports), `debug/memtrace`, the **Inter variable font**
(`@fontsource-variable/inter`, woff2 subsets: wght axis + opsz axis, normal/italic, latin/latin-ext/cyrillic/greek/vietnamese),
`ui/theme.css`; starts `audio/synth` wasm (first click has its blip), dev-log watcher, `suppressContextMenu()` (`ui/contextMenu.ts`:
browser right-click menu suppressed everywhere but text fields, default prevented only, events still propagate), mounts App,
`startModelsAfter(() => app.booting)` (voice/LLM load after boot). Browser APIs. Rust: loader + `#[wasm_bindgen(start)]`.

**App.svelte** (528): the router and lifecycle owner.
- `boot()` `:114-191`: `?bench` prepares bench settings (`debug/bench`), `?hud=0` hides HUD, `?debug` installs `__bench` (`:127`);
  progress steps (`app.boot={label,value}`): game data 0.05 → menu assets prefetch with (done/total) 0.08–0.14 → renderer 0.15
  (`host.rendererNow`) → portrait studio warm-up (one seeded face, ≤`PORTRAIT_LIMIT_MS`=3 s, `:167-174`) → menu picture 0.8 (decoded
  via `Image.decode()` before swap, ≤2 s, `:98-108`) → Ready. Each step bounded by `STEP_LIMIT_MS`=45 s (`within`). Then fetches
  the GameView chunk + session code, streams the rest of the game data, opens `?debugReport`/`?state` (dev, `:205-229`), runs bench.
- Screen switch `:391-422`: fatal → CrashScreen; booting → nothing (LoadingScreen below); `game` → `{#key app.sessionKey}`
  `<svelte:boundary>` GameView (an exception in UI render → crash screen kind `interface`, `:76-79`); else MenuBackdrop + one of
  CreateLand/CreateLayout/CreateTown/ChooseHousehold/CreateHousehold/ChooseHome/MainMenu.
- One LoadingScreen for boot and for game start (`:428-432`, keyed so the bar never runs back). Modal overlay (settings 880 px no
  outer scroll / load 680 / credits 520, `:434-438`). StreamIndicator, CrashScreen, update banner, PerfOverlay (F3, off-game,
  `:455`), Toasts (z 60).
- Effects: `--ui-scale` CSS var + `.reduce-motion` class on `<html>` (`:194-198`); 3D town behind Creation (`:243-266`, menu returns
  to its still picture: glide → `keepStill` → hide); portrait studio kept (`:274-277`); **catalog pictures prefetched in idle
  moments on New game screens, held in game** (`:284-294`); menu render settings live (`:297-301`); `host.cover(...)` when a
  full-screen menu covers the view → renderer draws only 2 more frames (`:303-306`, frosted glass keeps the last); **prepares the
  latest save behind the main menu** after the camera settles (500 ms / 250 ms), skipping unloadable saves with a toast (`:313-346`);
  F8 report / F3 perf off-game (`:352-358`, `game/input.ts:195 menuKey`); perf sampling 2 Hz off-game (`:366-383`).
- Pure parts: none (orchestration). Rust: an app state machine + async tasks (wasm-bindgen-futures), an error boundary = catch_unwind
  per frame of UI build is not available on wasm (panic=abort typical) → needs a design for "UI failed, game still savable".

**ui/app.svelte.ts** (230) `AppState`: `screen: 'menu'|'land'|'streets'|'town'|'household'|'create'|'home'|'game'`, `overlay`,
`request` (StartRequest), `sessionKey`, `dataReady`, `fatal`, `crash` (first reason kept, `:225`), `newVersion`; New game drafts kept
across steps with keys (`code`, `land: MadeLand`, `site`, `townName`, `layout: Layout`, `buildSeed`, `world: LaidTown`, `town`,
`offer`, `offerPage`, `household`, `mode` living/creative, `lifespan`, `emptyLot`, `home`, `play`); `liveBackdrop`, `menuStill`
(blob URL revoked 2 s after swap, `:218-222`), `booting`, `boot`, `loading`. Methods `newGame()`, `start()`, `toMenu()`,
getters `beyondCode`, `peopleSeed`, `residentHome`, `mover`, `homeRequest()` (`:145-228`). Pure except `$state` → Rust struct + change signals.

**ui/state.svelte.ts** (377) `GameState` (in-game, ~110 fields): clock (`day`, `minute`, `speed`, `quiet`, `weekday`), lists
(`sims`, `roster`, `everyone`, `former`, `households`, `plots`, `flats`, `relationships`, `rooms`, `objects`, `feed`, `journal`,
`toasts`; all `$state.raw`, replaced not mutated), household (`home`, `funds`, `rent`, `bills`, `expecting`, `creative`, `homeArea`),
selection (`selected`, `inspected`, `follow`, `walking`, `talkWith`, `talkFrom`, `viewPlot`, `lookInside`), open panels
(`pauseMenu`, `townOpen`, `journalOpen`, `plannerOpen`/`plannerFor`, `jobBoardOpen`, `perfOpen`, `customising`, `menu` (pie),
`socialMenu`), Build mode (`mode`, `buildTab`, `buildTool` (15 tools), `buildLook`, `placing`, `buySelection`, `buyFilter`,
`storey`/`storeys`/`lowestStorey`, `eyedropper`, `pickHint`, `undoSteps`/`redoSteps`, wall/room/paint/floor previews, `placeValid`,
`placeHint`, `placeRefused` (shake counter), garage and porch hover state, `landBrush`, `land`, `landGhost` SVG path), camera
(`watching`, `hudAwake`, `wallMode`), `stripHeight` (layout feedback for the town map), perf (`stats`, `threads`).
`$derived`: `occupied`, `furnishing`, `selectedSim`, `inspectedSim` (keeps the previous panel until a neighbour's details arrive,
`:284-294`). `reset()` per session. Toasts: `toast(text, ms=3500)` dedups same text (walk mode refusals several per second,
`:361-366`), `askToast` (buttons, stays), `dropToast`. Pure.

**ui/services.ts** (159): non-reactive handles set by the game layer: `content`, `assets` (icons), `previews` (SimPreviews:
portraits/stage), `items` (ItemPreviews: thumbnails/turntables/colour stage), `controls: GameControls` (≈70 commands the UI calls:
speed, select/inspect/follow, walk + `answer()` (LLM chat, AbortSignal), planner/goals/suggestions/purchases, careers, visit/goHome/
lookAt/lookInside, socialize, phone, useObject/useItem/walkTo/switchLamp/drawCurtains, cancelAction, wall mode, menus, Build:
setMode/setBuildTab/startPlacing/startMoving/resetSize/rotatePlacing/cancelPlacing/sell/repair/undo/redo/landReset/recolor/
colorPlacing/upgrade/toggleEyedropper/setStorey/garage/porch/setRoof/saveBlueprint/buildBlueprint/setBuildTool/pickStair/build/paint,
moveIn, debugReport, currentState; `:10-139`), `prepare(key, kind)` (read-ahead of a model/finish on hover). This interface
**is the UI ↔ game contract**; it ports 1:1 as a Rust trait.

---

## 2. Main menu and shell screens (`ui/screens/`)

| Module | Player-facing | How / inputs → outputs | Browser bits | Hard in Rust |
|---|---|---|---|---|
| `MainMenu.svelte` (266) | Continue (latest save, skips known-unloadable/too-new), New game, Load (badge = count), Settings, Inspect models (dev, `:63` → `inspect.html`), Credits | `latestSave()`; `app.start/newGame/overlay`; arrow-key list nav `kit/menuKeys.ts menuArrows` (`:46`), any key focuses the menu (`enterMenu`, `:33`); entrance animation (9 anims) | `location.href` | focus model + roving keyboard nav |
| `MenuBackdrop.svelte` (173) | golden-hour landscape behind menus + the last world's still picture fading in | **CSS + inline SVG, no JS; only transform/opacity animated** (`:302-307`); hidden when `app.liveBackdrop` | SVG, CSS gradients | vector art + gradient rendering (bake to a texture) |
| `LoadingScreen.svelte` (110) | game name, step label, progress bar; "Back to menu" after `SLOW_MS` | `out:fade` 420 ms (`:8,29`), bar by `transform` (`:92`), `role=progressbar` + `aria-valuetext` | svelte/transition | exit transitions (element outlives its state) |
| `PauseMenu.svelte` (171) | Resume, Save (named, `input.name` autofocus, Esc back `:66`), Load, Settings, Quit (Save and quit / Quit without saving / Cancel) | `session.save()` (`:21-46`), three views | text input | text field + autofocus |
| `LoadGame.svelte` (210) | list of saves: Load, Export (`Blob`+`createObjectURL`+`a.download`, `:33-41`), Delete (confirm), Import a save (`<input type=file>`, `:48,121`); `tooNewFor` disables | `persistence/saves` | File API, downloads | file picker + download need JS glue (web-sys `HtmlInputElement`/`Blob` is fine) |
| `SettingsPanel.svelte` (883) | 7 pages (`:61-69`): Performance (graphics, shading, resolution, fpsCap, renderer), Gameplay, Camera & time, Interface (uiScale, clock24h, reducedMotion, showFps), Audio (7 volumes/toggles), Voices (voices, devices, writer=LLM, subtitles; voice sample, model download state `llmStatus`, `:100-200`), Controls; Diagnostics: copy game state to clipboard (`:51-57`), paste a state (`:42`); Reset this page (confirm) | vertical `role=tablist` with arrow keys + roving tabindex (`:80-87,283-286`); `settings` store persisted to `localStorage` key `open-sims-wasm.settings` with cross-tab `storage` event (`settings/settings.svelte.ts:94,256,311,322`); last page remembered per visit | clipboard, localStorage, range/select/toggle | many control kinds; clipboard read needs permission flow |
| `SettingRow.svelte` (90) | one setting: name, hint, badges ("Next load", "Experimental"), ⓘ details | layout only | — | — |
| `Credits.svelte` (63) | static licences | — | — | long text, scrolling |
| `CrashScreen.svelte` (190) | the game can't go on: Save and reload (when only render/UI broke), Reload, Save a debug report, Main menu | `services.controls.debugReport`, `location.reload()` | — | must render **without** the failed subsystem (a Rust UI drawn by the wgpu renderer cannot show "drawing broke": needs a DOM fallback) |
| `GameView.svelte` (154) | game screen: prepares then starts the session (`host.prepare` then `host.start`, `:26-64`), HUD hidden (`visibility`) until the fly-in ends (`:116`); Planner/Creation/CustomiseColours/PauseMenu; error card "Couldn't start the game"/"Couldn't open this save" | live settings → `session.applySettings` (`:67-71`); **menu pause** when pause/overlay/planner/crash or window blurred and `pauseOnBlur` (`:77-79`, `svelte:window onblur/onfocus`) | window focus | — |
| `StreamIndicator.svelte` (101) | "streaming" pill until all files cached, hides 4 s after 100 % (`:10-17`) | `assets/stream` progress | — | — |
| `PerfOverlay.svelte` (170) | F3: fps, frame times, draws, GPU ms, threads; debug report button + note field (`:10,100`) | `game.stats`, `game.threads` | text input | — |
| `Toasts.svelte` (87) | toasts bottom (top outside Live); ask-toasts with buttons (`:12-19`), `aria-live=polite` | `state.svelte.ts:361-377` | — | live-region a11y |

`kit/Modal.svelte` (101): scrim click closes, **Escape in capture phase** closes before game shortcuts (`:9-16`), `role=dialog aria-modal`,
width param, `scroll` false = content scrolls its own parts. No focus trap. `kit/MenuItem.svelte` (141): dark-glass menu entry
(primary/quiet/danger, badge, arrow). `kit/Busy.svelte` (99): spinner + label + determinate/indeterminate bar, `role=status`.
`kit/Segmented.svelte` (88): radio group, arrow keys skip disabled, roving focus (`:25-37`). `kit/Toggle.svelte` (36): `role=switch`.
`Icon.svelte` (26): 134 SVG icons resolved by `services.assets.icon(key)`; tinted ones are **CSS `mask` over `currentColor`**
(`:12,20`), others `<img>`. Rust: rasterise SVGs (resvg) into an SDF/alpha atlas, tint in shader.

---

## 3. New game, steps 1–5 (`ui/screens/`, `ui/kit/TownStage`, `ui/townedit/`, `ui/land/`)

Flow and keys are pure in `ui/newGame.ts` (387: `STEPS`, `stepLabel`, `Chosen`, world code `codeFrom/firstCode/withSeed`, keys
`landKey/townKey/buildKey/peopleKey` that decide whether a later step remakes its world, `layoutPlan`, `whatGoes/goesWords`
(what a reset throws away), `landStats`, `offerPage`, `moveInRequest`, `householdsAhead`) and `ui/homes.ts` (101: `HomeRef`,
`homeOffers`, `homesForSale`, `homeRows`, `storeyName`). Tests: `newGameFlow` (16), `newGameReport` (6), `moveIn`, `householdOffer`, `homes`.

**`SetupShell.svelte`** (463): shared frame of steps 1–3: slim left panel (back, "Step n of 5 · X", name field, scrolling choices),
the world filling the rest, the way on top-right, world stats top-left, **making panel** listing worker `WorldStep`s then renderer
`TownBuildStep`s ticking off in any order, `role=status aria-live` (`:84`); `use:avoid` registers elements the lot tags must not cover
(`:61` → `menuScene.avoid`). Container queries for narrow widths. 18 animations.

**`kit/TownStage.svelte`** (590): the interactive 3D town of the New game screens. Pointer: left drag orbit / right or Space+drag pan
(`menuScene.drag`), wheel zoom to cursor `exp(-deltaY*0.0015)` (`:375-377`), click picks a plot (`menuScene.plotAt`), a `StageTool`
(`kit/stageTool.ts`) takes the left button for land brushes / editor tools (`toolDown/Move/Up` `:258-300`), pointer capture,
`pointercancel`. Keys: WASD/arrows pan, Q/E turn, R/F tilt, Home reframes, held keys integrated per rAF by `dt` (`:155-181`), ignored
while typing (`:138`), Esc cancels a stroke, Space = grab. `ResizeObserver` (`:305`). Lot labels pinned over roofs via
`menuScene.pin(plot, el, rank, capped)` (`:381-390`) and laid out per frame by `game/tagLayout.ts layoutTags` in `menuScene.ts:571-587`.
`claimNearest` near-plane claims (`:22-28`). Shots (`menuScene.shoot` world/area/lot/overview, `:315-320`).

| Step | Module | What the player does | Notes |
|---|---|---|---|
| 1 Land | `CreateLand.svelte` (752) | place kind (heath/river/island…), size, hills, woods (Segmented), seed/world code typed/pasted/copied/rolled (`input.code` `:484`, Enter/Esc `:174`, `navigator.clipboard.writeText` `:186`); "Shape the land" view with `LandPalette` brushes; undo/redo/reset; confirm before throwing shaping away (`SetupConfirm`, `role=alertdialog`) | makes the land in the **town worker** (`game/townJobs.ts townJob`, `Superseded` on newer request), `menuScene.prepare/show` with step ticks (`:73-117`, 300 ms settle debounce `remake`); brush → `land/landStroke.ts` on `menuScene` surface (`:236-239`); `installLandHook` → `window.__land` for `tools/bench/land.mjs` (`:414`) |
| 2 Streets & zones | `CreateLayout.svelte` (538) | town name (+dice), town size, villages (choices the land can't hold disabled), Propose again, Move the town (click on land, ghost box projected `:256-290`), Clear all, Clear zones; editor tools `LAYOUT_TOOLS` | `townJob('layout')`; blocked states ("A problem in the list…", "Zone room for two homes"), lot highlight `menuScene.highlight` (`:386-389`) |
| 3 Build | `CreateTown.svelte` (392) | Build again (another build seed, confirm "your N changes go"), name, editor `BUILD_TOOLS` (Select, Street, Lot, Village, Remove; Build up and Civic on cards) | `townJob('build')`, `keepHouses` |
| 4 Household | `ChooseHousehold.svelte` (728) | the town's households as cards (members, traits, home street/village), Show others (paging), New neighbours, neighbour count slider (`type=range` `:301-307` → `populateTown`), Living/Creative, lifespan; choose one to play or Create your own | hover → lot highlight with 160 ms off-delay (`:128-134`), card `scrollIntoView` smooth unless reduced motion (`:206`); `SimPreview` portraits |
| 4b Creation | `CreateHousehold.svelte` (1251) | household name; members (add/remove/Surprise/Randomize); tabs Identity / Look / Traits / Perks / Bonds (`:72`): name (+dice), age stage, gender, career field/track/level (selects `:494-502`), look (wardrobe from `services.previews.wardrobe`, face sliders, colours, roll/reset face), voice (choose, pitch/speed/depth sliders, **Hear** → `voice` TTS → `playClip` + stage lip-sync visemes, `:240-262`), traits/perks (point budget), attraction, bonds between members with warnings | 12 inputs, 35 aria attrs; `kit/SimStage.svelte` live 3D creator (second engine, drag turn, zoom Full body/Face, `:26,77-80`); also used in-game by `Creation.svelte` (42) for an empty home |
| 5 Home | `ChooseHome.svelte` (1127) | the whole world; chips glide to main town / villages / Whole world (`:207-210`, `:641-656`); homes lit "Within savings" / "All for sale" (faint ring); hover says price + bedrooms; click picks + glides in; garden size; flats of a building as radios (`:492`); a keyboard list of homes (`aria-expanded`, arrow keys + `scrollIntoView` `:304-320,572-606`); Move in (confirm "Move in anyway" when it leaves things) | `game/townJobs.furnishAhead`; 37 deriveds, 25 aria; `menuScene.show(town, slot)`, highlight `marked/dear` (`:400-408`) |

**Town editor** (`ui/townedit/`, steps 2–3). `TownEditor.svelte` (290): tool palette (one in hand, Esc puts it down), undo/redo/reset
(Ctrl/⌘+Z, Shift redo), the tool's card and the picked thing's card, hover hint line, Problems list (blocking first, click flies there),
"bringing the town up to date" line (13 aria, `aria-live`). Cards: `SelectCard.svelte` (399: home → other house/garden/remove; flats →
count × storeys; places; civic swap; street → rename (`RenameField`), kind street/lane/avenue/country road, one-way/two-way/flip,
remove with what goes; village → move), `StreetCard.svelte` (188: kind, one-way + direction, clear the way, what goes along, stretches
after bridge splits), `LotCard.svelte` (129), `VillageCard.svelte` (62), `ZoneCard.svelte` (94: five uses as colour chips, Erase, size,
"Beside streets only"), `RenameField.svelte` (51: commit on blur/Enter, Esc reverts, refused edit reverts with why).
Logic (pure or near-pure, `.svelte.ts` only for `$state`): `session.ts` (455: `EditSession` plan draft, settled town, `TownHistory`
undo, Problems; timers `QUIET`=1200 ms after edits, `QUIET_ONE`=250 ms, `CHECK_AFTER`=40 ms, `REFUSED_SHOW`=4 s, `:34-42`; "no Svelte
in it, so tests drive it"), `editor.svelte.ts` (504: wraps it; ghosts/zones/hints via `menuScene`), `tools.ts` (113: `TOWN_TOOLS`,
`LAYOUT_TOOLS`, `BUILD_TOOLS`, `toolsFor`), `streetTool.ts` (570: click points or freehand drag, magnet to roads/dead ends/world edge
`PULL_PX`=28 px (10–40 m), `AUTO_JOIN`=24 m carry-on, Enter/double-click ends, arrow ghosts), `streetLive.ts` (462: live verdict per
pointer move, **"well under 5 ms on a city"** `:3`), `lotTool.ts` (199), `villageTool.ts` (189), `zoneTool.ts` (113: drag = one stroke =
one undo), `removeTool.ts` (96), `selectTool.ts` (29), `pick.ts` (134: picks on the plan draft, keys stable across edits),
`ghosts.ts` (76: plan vs on-screen diff by identity), `problems.ts` (239: `townCheck.ts` checks), `checkJob.ts` + `check.worker.ts`
(**Problems in a Web Worker**: a city's checks take seconds; main-thread fallback), `settle.ts` (49: the only path to settle, town
worker `edit` job), `layoutApi.ts` (158), `words.ts` (79), choice stores `lotChoice/streetChoice/villageChoice/zoneChoice.svelte.ts`.
Tests: `townEditor` (23), `streetTool` (31), `editStreets` (48), `zoneTool` (9), `streetTool.slow`, `townEditor.slow`, `editSettle.slow`,
`editVillages.slow`. All of this is pure logic over drafts: ports 1:1.

**Land brushes** (`ui/land/`, step 1 and Build › Land). `landTools.ts` (219, pure: `LAND_GROUPS` four groups, `SIZES`, `HEIGHTS`,
slider↔size mapping, `brushOf`, `cursorOf`, `costLabel`, `stopsAtFunds`; tests `landTools` 13, `landMode` 11). `landStroke.ts` (202:
pointer → `LandEditor` strokes, `move` **once a frame while held so a still brush keeps working**, redraw stamp rect at once, whole
stroke at end, mountain ghost as SVG path `ghostPath`). `LandPalette.svelte` (411: tools as radios, size/strength/height sliders
(3 `type=range`, `.palette .slider input[type=range]` driven by `land.mjs`), undo/redo/reset, one status line `aria-live`; column
in step 1, row in the dock). `landHook.ts` (209: `window.__land` scripted strokes for benches, timed per frame).

---

## 4. In-game HUD, Live mode (`ui/*.svelte`)

`Hud.svelte` (82) composes: TownTags, ChosenPin (live), TopBar, then Live: TownSide, PlacePill, HouseholdStrip, SimPanel, Journal,
EventFeed; Build: FurnishPanel, BuildPanel, HomePanel, LandTools, BuyFx; always PerfOverlay, PieMenu, SocialMenu, WalkView, TownPanel,
JobBoard. **Container query** `@container hud (max-width:780px)` moves `--top` to 128 px (TopBar wraps to two rows, `:64-70`).
**Quiet HUD**: while the director camera watches and `hideHudWhileWatching`, everything fades out until the mouse moves (`:71-81`).

| Module | Player-facing | Inputs → outputs, interactions | Notes |
|---|---|---|---|
| `TopBar.svelte` (444) | household name; Live/Build tabs (`role=tablist`, `:66-68`); **day bar** sunrise→sunset (`town/dayBar.ts`, pure); clock (12/24 h); speeds 0–4 (`.speeds button`, `aria-pressed`, `:87`); Planner P, Journal J, Town map M (`aria-controls=town-map`); funds (debt red, tabular nums) with **money floats** drifting off (`moneyFloats.svelte.ts`: 1.6 s, ≤3, `:41-44`; static with reduced motion); storey up/down (PgUp/PgDn); wall mode (W: up→cutaway→down); pause menu (Esc) | `services.controls.*` | 14 aria, 7 anims incl. `drift` keyframes |
| `HouseholdStrip.svelte` (286) | bottom strip: each member (portrait, doing what, where, lowest need), click inspect, **double-click follow** (`:68-69`), guests; empty home → "Creation" (`:49`) | `bind:clientHeight={game.stripHeight}` (`:46`, layout feedback to TownPanel); progress by `transform` not width ("updates restart it ~8×/s", `:231`) | container query |
| `SimPanel.svelte` (633) | the inspected resident: Walk as (enter/exit walk), Follow (F), Close (Esc); traits/perks with tooltips; needs bars; tabs Now / People / Feelings / Career / Skills / Phone (`:16,28`, Career for grown-ups of the household, Phone for household); action queue with cancel (`:171`); Plan button → planner; `TodayTimeline` | `game.inspectedSim` | bars by transform (`:326`) |
| `CareerTab.svelte` (339) | job, performance bar (`role=progressbar`), promotion outlook, Find a job → JobBoard, Quit; job suggestions with Join | pure helpers inline (could move to `.ts`) | `toLocaleString` |
| `SkillsTab.svelte` (142) | skill levels vs job/promotion needs, progress bars with aria values | | |
| `PhoneTab.svelte` (256) | phone actions alone (scroll) and per contact (text, call, invite over, ask to come over), disabled with why on hover (`:82-87`) | `controls.phone(action, contact)` | |
| `TodayTimeline` (planner/, 94) | one day as a thin bar: blocks, how they went, work, now; click → planner | | `onkeydown={() => {}}` stub (`:28`) |
| `PieMenu.svelte` (114) | radial object menu at the click point: items on a circle (`position(i,n)`, `:17-20`), clamped to the screen (`:14-15`), cost shown/disabled when poor; walk here / eat / clear / lamp / curtains / use | `game.menu` set by `session.ts`; `use:closeOutside`; `role=menu/menuitem`; fly/pop keyframes | radial layout + per-item stagger |
| `SocialMenu.svelte` (235) | the other resident: friendship/romance bars, chemistry; **Talk…** (typed LLM chat; disabled unless the model is chosen in Settings, `:58`); social options by category with success chance | options arrive async (`null` = loading) | |
| `WalkView.svelte` (136) | walk-mode crosshair + key help; **chat** dialog: lines (`aria-live`), text field (autofocus, 200 chars, Esc closes), Say → `controls.answer(said, last 8 lines, AbortSignal)`, "… is thinking", aborted on close (`:15-43`) | the only free-text conversational input; **IME matters here** | |
| `EventFeed.svelte` (96) | story events sliding in, click "Show" (`controls.showEvent`); hidden when journal/map open | `aria-live` | slide/fade |
| `Journal.svelte` (184) | the household's story by day, all or big moments; Show them | `story.ts` (pure: sentence, icon, tone, time) | |
| `PlacePill.svelte` (48) | under the top bar: lot and hamlet the camera looks at, **polled every 300 ms** (`:12-19`) | `place.ts` (pure, 157: `placeAt`, `lotTitle`, `tripText`, `rideText`, `taxiText`) | |
| `TownPanel.svelte` (712) | in-game **town map** (SVG): plots, roads, greens, zones, hamlets, trails dashed, residents as dots (polled 2 Hz) and the camera (rAF, redrawn only when moved >0.25 m) (`:124-143`); pan drag / wheel zoom 1–12× / + − buttons / Whole town (`:154-187,361-364`); labels constant screen size (`mapView.ts layoutLabels`); click picks, **double-click or Look here** flies the camera; lots keyboard-focusable (Tab, Enter picks, Enter again looks, `:215,326`); flats list; Visit / Go home / Send home; Bigger/Smaller; `role=dialog` | `townMap.svelte.ts` (source filled by session), `mapView.ts` (138 pure: viewBox, `screenToMap`, `mapToScreen`, label layout; test `townMap` 19) | SVG `<path fill-rule=evenodd>`, `<polygon>`, transforms: needs a 2D vector path renderer |
| `JobBoard.svelte` (780) | every job: search (autofocus, `:223,304`), only-eligible checkbox, grade chips, rows with Join / Join on probation (shortfall); Esc closes (capture, `:215-230`); scrim | 16 deriveds over all careers × levels | long list (virtualise) |
| `town/TownTags.svelte` (501) | zoomed-out **town view labels** over residents, places, homes for sale, street/area names; fade with `townView.blend` (0.2→0.5, quantised to 1/20 so the store changes rarely, `:140-145`); filters in the tag menu (persisted, `townHud.svelte.ts:29,52` localStorage); a click acts (`tags.ts TagAction`); hover reach 24 px | per frame: project anchors (`townView.project`), measure size **only when the text changed** (`:183-189`), `layoutTags` **skipped when inputs equal last frame** (`sameAsLaid`, `:249-262`), panel boxes re-queried **2×/s** (`:276-290`), DOM writes only on change | pure content in `town/tags.ts` (350), `places.ts` (212), `today.ts` (91), `workplace.ts`, `fade.ts`, `kinds.ts`, `liveWorld.ts`; layout `game/tagLayout.ts` (174); test `townTags` 32, `tagLayout` 6 |
| `town/TownSide.svelte` (368) | town view's left column: the clicked tag's card (one of your people: visit/call; a place: open/closed, hours; a building: flats each to look inside or visit), "Today in <town>" (next shifts, school, visits; who is away), tag menu filters | `town/chosen.ts` + `chosenView.svelte.ts` (pure); test `chosenBuilding` 13, `flatHome` 4 | 17 deriveds |
| `town/ChosenPin.svelte` (135) | pin over the clicked building: icon, name, how many inside; clamped on screen without its stem when off-screen | rAF, `style.transform` only on change (`:31-56`) | |

Interface sounds: `ui/sfx.ts` (49): `play(sound)` blips synthesised by `crates/sound` via `audio/synth.ts` + mixer, rate-limited by
`performance.now`; called from many components (`play('tab')`, place/pick/money).

---

## 5. Build mode (`ui/buy/`, `FurnishPanel`, `HomePanel`, `BuildPanel`)

`buy/BuildDock.svelte` (215): one dock at the foot for all four tabs so tabs and actions never move; header line + body; **folds to the
header while something is in hand, reopens when the pointer comes back to any part of the dock** (`onpointerover/leave`, `focusin/out`,
`:59-71`); body `inert` while folded (`:110`); Undo/Redo (Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y, counts from `game.undoSteps`), eyedropper (E).
`BuildTabs.svelte` (76): Furnish (V) / Construct (C) / Home (O) / Land (G) (`role=tab`).

| Module | Player-facing | Notes |
|---|---|---|
| `FurnishPanel.svelte` (456) | the catalog: search (`type=search`, `:170`; Esc/Enter keys `:143`), category chips (+ "Other"), planner/wish filter chip ("Show everything"), grid of item tiles; "Nothing matches · Clear"; card above the dock for the item in hand / owned item picked (Put it back / Done) | filters `content.shop` (all priced objects) by search haystack (`summarize`), activity/skill/defs filter, category groups order (`:62-87`); `lovers` (who loves it by traits) and `owned` counts derived per update (`:43-61`); per-category hue by golden angle (`:30`); `ResizeObserver` for overflow (`:113-120`). Not virtualised: relies on lazy thumbnails |
| `ItemCard.svelte` (250) | tile: 3D picture filling it, price in a corner; refused pick shakes, pick pops (rAF-restarted animation `:55-63`); hover → `ItemHoverCard` + `services.prepare(model)` read-ahead (`:86-88`); focus does the same | 8 anims |
| `Thumb.svelte` (100) | catalog picture drawn in 3D **once within 160 px of view** (`IntersectionObserver rootMargin:'160px'`, `:18-20`), cached (`cachedThumbnail`), placeholder glyph | images are blob/data URLs from the preview engine |
| `ItemHoverCard.svelte` (225) | what it's worth: needs filled, skills, feelings, per-use cost, lovers; floats above the pointed card, clipped to the room above the dock | `buy/catalog.ts` (233, pure, cached per def; test `catalog` 3) |
| `ItemDetail.svelte` (503) | owned item: turntable, upgrade, move, recolour, sell, repair, reset size, rotate | 24 deriveds |
| `Turntable.svelte` (189) | drag to turn: pre-rendered frame strip (`services.items.turntable(key, fp, FRAMES, painted)`), pointer capture (`:41-102`) | images stacked, one visible |
| `CustomiseColours.svelte` (316) | colour studio over Build: live turning item (`services.items.stage(el, model, footprint)`, `:76-82`), parts list (`role=radio`), At rest / In use (opens a fridge etc.), Reset all, Cancel/Done (one edit, one undo); Esc = Cancel (`session.ts:2006`) | 5 effects |
| `ColorSwatches.svelte` (111) | palette, As made, own colour via `<input type=color>` (live `oninput`, settle `SETTLE_MS` debounce, `:22-45`) | native colour picker: must be rebuilt |
| `BuildTools.svelte` (281) | Construct toolbar in groups: wall, room, fence, gate, paint, floor, door, window, stairs, garage, porch, roof, remove, move, blueprint; one how-to line | |
| `LookPicker.svelte` (639) | looks for the tool in hand: wall form full/half, covering swatches (auto + content finishes, hover read-ahead `services.prepare(finish,'wall'/'floor')`), floor, door/window/fence styles as little drawings (SVG made from content: finish, colour, leaf, glazing; `multiply()` colour blend `:80`), roof style + colour, stairs, garage build/sell with price, porch mode/size steppers | 39 aria (radio groups) |
| `Blueprints.svelte` (156) | save the house as a named blueprint (in this browser), build one on an empty lot, delete | `controls.saveBlueprint/buildBlueprint` |
| `BuyFx.svelte` (250) | **cursor companions**: tag beside the pointer (what a click does + cost, red if not; keys R/Esc with something in hand), shakes on refused placement (480 ms, `:117-122`); money floats from the pointer (`MoneyFloats`) | `svelte:window onpointermove` (`:18,138`) |
| `LandTools.svelte` (113) | Build › Land: `LandPalette` row across the dock, Reset the land | |
| `FirstTip.svelte` (59) | first-time tip per panel until dismissed (Settings › Interface brings back) | persisted |
| `HomePanel.svelte` (317) | Home tab: rooms with kind, size, scores (floor plan tinted meanwhile), wishes, broken things (Repair), family (Adopt baby/child), weekly cost | |
| `BuildPanel.svelte` (10) | wrapper | |

---

## 6. Planner and goals (`ui/planner/`)

- `Planner.svelte` (498): modal-ish full view (pauses game, covers renderer: `App.svelte:305`); who: household template or a resident;
  activity chips **dragged onto the week** (`chipDown` + window pointermove/up, `:71-90,151`), skill select, presets select; edits
  **debounced 300 ms** before `setRoutines`, re-sync after (`:33-48`); selected block editor: activity/skill selects, days toggles,
  Every day, time inputs (`:226-262`); skip household routine.
- `WeekGrid.svelte` (402): 7 × 24 h calendar; drag to move (also across days), resize from bottom edge (`.handle`), click selects, click
  empty slot adds the chosen activity; snapping (`planner.ts SNAP`); keyboard on blocks (`onKey`, `:127-140`); read-only layers
  (template hatched, dimmed where skipped; work shifts; how this week went); pointer capture; window listeners (`:159`).
- `GoalsPanel.svelte` (435): life goals with **HTML5 drag-and-drop reordering** (`draggable`, `dragstart/over/drop/end`, `:145-161`;
  `moveGoal`), remove, suggestions accept/dismiss (max goals), purchase requests Buy/No, add goal form (selects goal/skill/item/field
  + number target, `:201-224`), home wishes with actions (`homeWishes.ts` pure: catalog filter, Build mode, repair).
- `planner.ts` (156, pure: `DAY`, `WEEK`, `SNAP`, colours, `segments`, `overlaps`, `conflicts`, `dayBlocks`), `ideaToasts.ts`
  (153: ask-toasts for goal ideas/purchases/wishes, auto-dropped when gone; `session.ts` calls `ideas.update(game.sims)` each UI update).
  No dedicated tests.

---

## 7. Pure helpers (port 1:1)

`format.ts` (65: `clock` 12/24 h, `money` with **one cached NumberFormat** (`toLocaleString` re-creates it per call; prices are shown
by the hundreds), `needColor`, `moodLabel`, `timeAgo`, `WEEKDAYS`, `gradeLetter`, `lifespanHint`), `relationship.ts` (44, thresholds
mirror `sim-core/src/social.rs`: port by calling sim-core directly), `story.ts` (160), `homes.ts`, `newGame.ts`, `place.ts`,
`mapView.ts`, `buy/catalog.ts`, `land/landTools.ts`, `planner/*.ts`, `town/*.ts`, `townedit/*.ts` (except the `.svelte.ts` wrappers),
`debugReport.ts` (27). `kit/menuKeys.ts`, `kit/popup.ts`, `contextMenu.ts` are DOM behaviours (become UI-toolkit features).
English strings are inline everywhere (no i18n layer); plurals/sentences built in code (`townedit/words.ts`, `story.ts`).

---

## 8. Keyboard map (where handled)

Game keys (`game/session.ts:1989-2160`, ignored while focus is in input/textarea/select/contenteditable `:1991`; repeat only for
`REPEATING` keys): Space pause, 0–4 speed, PgUp/PgDn storey, F follow, H frame house, J journal, C construct, G land, O home,
P planner, M map, W walls, F3 perf, F8 debug report, R rotate (Shift: 15°), E eyedropper, Delete/Backspace sell/remove, B build,
V furnish, L live, Tab cycles residents (on scene only), Ctrl/⌘+Z undo, Ctrl/⌘+Shift+Z / Ctrl+Y redo (`game/input.ts:178-199
routeKey`; test `keys` 8). Escape ladder: pause menu → colour studio → Creation → walk → map → eyedropper → land stroke → item in
hand → Build → menus → chat → journal → follow → inspect → pause menu (`session.ts:2001-2046`). Modal/JobBoard take Escape in the
**capture phase** first. Walk mode WASD/QE/F (`game/walk.ts`). New game: TownStage camera keys, editor Esc/Enter/Ctrl+Z, menu arrows.
Rust needs: a focus model (focused widget eats keys), capture-vs-bubble ordering, `key` (layout-aware char) vs `code` (physical:
TownStage uses `e.code`), repeat flag, modifier state, `preventDefault` for Space/Tab/F3/F8.

---

## 9. Styles, fonts, animation

- `theme.css` (422): tokens (`:1-40`): Inter Variable stack, text colours (muted ≥4.5:1 on glass), accent `#5b7cfa`, good/warn/bad,
  **glass** `rgba(255,255,255,.72)` + 1 px border + `--glass-blur: 20px` **backdrop-filter** (43 uses in 14 files), radii 10/14/20/pill,
  two shadows, `--ease cubic-bezier(.22,1,.36,1)`, `--fast` 140 ms, `--slow` 320 ms; `.glass`, `.btn` variants, `.tabular`
  (tabular-nums), `.meter-fill` (scaleX, `:227`), tones; **UI scale = CSS `zoom: var(--ui-scale)`** on `.scaled` roots (`:139-141`;
  every pointer maths divides by `settings.uiScale`); reduced motion zeroes all durations (`:258-263`; plus `systemMotion` from
  `prefers-reduced-motion`, `settings.svelte.ts:291-295`); speech bubbles (tones love/angry/bad/good/wish, thought clouds, subtitle
  text growing the bubble, pop) and room tags.
- Counts across the UI: `display:flex` 326, `display:grid` 111 (`grid-template` 60), container queries in 9 files, `box-shadow` 135,
  linear/radial/conic gradients 35/12/1, CSS `mask` 14, `clip-path` 3, ellipsis/line-clamp 29, scroll areas (`overflow:auto`) in 23
  files, 55 `@keyframes`, 132 `transition:`/`animation:` declarations (36 files), `title=` tooltips 197 in 45 files.
- Type: font sizes 10–22 px (most 11–13 px, half-pixel sizes 10.5/11.5/12.5 used 62×), weights 500/550/600/650/700/750/800 (variable
  axis needed: 550/650/750 are not static weights), tabular numerals, `-webkit-font-smoothing: antialiased`, `user-select:none` globally.
- Rule followed everywhere: animate only `transform`/`opacity` (compositor), never width (`HouseholdStrip.svelte:231`, `SimPanel.svelte:326`,
  `MenuBackdrop.svelte:302-307`).

---

## 10. Accessibility in place

Roles: `dialog` (7: Modal `aria-modal`, TownPanel, JobBoard, SocialMenu, WalkView chat, PauseMenu, CustomiseColours), `alertdialog`
(SetupConfirm), `tablist/tab` (TopBar, SimPanel, FurnishPanel, Settings vertical, CreateHousehold, BuildTabs), `radio` groups (LookPicker
39 aria, ChooseHome, CustomiseColours, LandPalette), `switch` (Toggle), `menu/menuitem` (PieMenu), `progressbar` with value/valuetext
(LoadingScreen, CareerTab, SkillsTab), `status` / `aria-live=polite` (8 files: Toasts, EventFeed, WalkView lines, LandPalette, Busy,
SetupShell, TownEditor, SelectCard). `aria-pressed`, `aria-expanded`, `aria-controls`, `aria-label` on icon buttons, roving tabindex
(Segmented, Settings tabs), arrow-key menus, `:focus-visible` outlines, `inert` (BuildDock fold), keyboard paths for map lots and the
home list. No focus trap in modals; some click-only `div`s with `svelte-ignore a11y_*`. The Playwright benches depend on these names.

---

## 11. Browser APIs the UI touches (each needs a Rust/web-sys answer)

`requestAnimationFrame` (7 files), `ResizeObserver` (FurnishPanel, TownStage; `bind:clientWidth/Height` in TownPanel, HouseholdStrip),
`IntersectionObserver` (Thumb, SimPreview), `setPointerCapture` (TownPanel, WeekGrid, TownStage, Turntable), HTML5 DnD (GoalsPanel),
`dblclick` (TownPanel, HouseholdStrip), `wheel` (TownStage, TownPanel, TownTags), `navigator.clipboard.writeText` (CreateLand,
Settings), `<input type=file>` + `Blob`/`createObjectURL` download (LoadGame), `<input type=color>` (ColorSwatches), `<select>`
(~12 in Planner/GoalsPanel/CreateHousehold), `type=range` (17 in 5 files), `type=number`, `type=search`, checkboxes, 20 free-text
fields (names, seeds, search, save name, blueprint, chat, debug note; none handle `compositionstart`/`isComposing`, so IME works only
because native inputs do it), `scrollIntoView` (3), `.focus()` (6), `localStorage` (settings, tag filters, first tips), `Worker`
(Problems check), `Image.decode`, `location.reload/href`, `window` blur/focus, `matchMedia(prefers-reduced-motion)`, `title` tooltips
(native), `contextmenu` suppression, `zoom` CSS for UI scale, `backdrop-filter` blur of the live canvas.

---

## 12. Tests covering the UI (all pure modules; bun test)

`newGameFlow` (16), `newGameReport` (6), `moveIn`, `householdOffer`, `homes` (4), `catalog` (3), `townTags` (32: dayBar, fade, places,
tags, today, workplace), `chosenBuilding` (13), `flatHome` (4), `townMap` (19: mapView, place), `townEditor` (23: ghosts, session,
settle), `editStreets` (48: problems, words), `streetTool` (31: pick, tools), `zoneTool` (9), `landTools` (13), `landMode` (11),
`worldSoundOf` (state.svelte), slow: `streetTool.slow`, `townEditor.slow`, `editSettle.slow`, `editVillages.slow`. Adjacent:
`uiUpdates` (UiMirror), `keys` (routeKey), `tagLayout` (6), `menuStill`. Components: none; end-to-end: `tools/bench/*.mjs` via
Playwright (§0). All these tests port to `cargo test` with the modules.

---

## 13. What a pure-Rust UI must provide (requirements, from the above)

1. **Layout**: flex + grid (incl. `grid-template` areas/auto-fill for the catalog), absolute overlays, container-width breakpoints
   (780 px TopBar, 9 files), min/max/clamp, aspect-ratio (TownPanel), intrinsic text sizing, ellipsis/line clamp, `zoom`-style global
   UI scale 0.x–1.x. (taffy covers flex/grid.)
2. **Text**: shaping + wrapping of Inter Variable with the wght axis at arbitrary weights (550/650/750) and opsz, tabular numerals,
   half-pixel sizes, subpixel-positioned AA glyph atlas (cosmic-text/parley + swash or an SDF/MSDF atlas), Latin/Cyrillic/Greek/
   Vietnamese coverage; text measurement API (tags measure their size when the words change).
3. **Text input + IME**: 20 single-line fields with caret, selection, clipboard copy/paste/cut, maxlength, placeholder, autofocus,
   Enter/Escape semantics, right-click menu kept for text fields; IME composition (CJK/accents) and mobile keyboards: on the web this
   practically requires a hidden/overlaid real `<input>` or `<textarea>` positioned at the caret (winit/egui approach) — the one
   place a little DOM stays.
4. **Controls**: buttons, toggles/switches, segmented radios, tabs, sliders (range with step and live/commit events), selects
   (dropdown popups that can escape a scroll area), number fields, checkboxes, colour picker (to build), file import/export.
5. **Input**: pointer events with capture, button/chord detection (right-click cancels a taken drag), drag threshold 6 px, dblclick,
   wheel (pixel/line deltas), hover with enter/leave and per-element hit testing *through* a transparent HUD to the 3D canvas (HUD
   areas opt in), outside-press to close popups, DnD reordering, keyboard focus traversal (Tab), roving focus, capture-phase key
   handling, `key` vs `code`, repeat filtering, window blur → cancel gestures.
6. **Scrolling**: ~23 scroll areas (catalog, job board, settings pages, lists) with wheel/trackpad momentum, scrollbars, scroll-into-
   view (nearest, smooth unless reduced motion), lazy content by visibility (thumbnails within 160 px).
7. **Drawing**: rounded rects with borders, multi-layer box shadows, linear/radial gradients, **backdrop blur (20 px) of the 3D frame
   behind glass panels** (cheap in a GPU UI: blur the scene's colour target once per frame into a mip/pyramid and sample it under
   glass), alpha-masked tinted SVG icons (134), images from the preview engine (portraits, thumbnails, turntable frames: in Rust
   these become GPU textures directly, no blob URLs), 2D vector paths with even-odd fill and dashes (town map, land ghost, LookPicker
   drawings, menu backdrop: lyon tessellation or vello).
8. **Animation**: transitions on hover/press/appear (opacity/transform, `--ease` curve, 140/320/420 ms), keyframe loops (pulse,
   shimmer, spinner, drift), exit transitions (element kept until faded), staggered pops (pie menu), all disabled by reduced motion.
9. **World-anchored overlays**: per-frame projection of world points to screen (tags, pins, bubbles, room tags, ghosts), greedy
   collision layout (`tagLayout.ts`) with obstacles = the HUD panels' boxes (needs the UI's own layout rects: free in Rust), drawn
   in the same pass as the HUD. In Rust this becomes cheaper than today (no DOM style writes, no `getBoundingClientRect` 2×/s).
10. **Accessibility + automation**: a semantic tree (roles, names, states, live regions) for screen readers and for Playwright's
    `getByRole/getByText`. AccessKit's web adapter is immature; options: (a) mirror an invisible ARIA DOM from the Rust widget tree,
    (b) rewrite the ~40 bench selectors onto `__bench` hooks and accept weaker a11y, (c) keep the UI in the DOM driven from Rust
    (Leptos/Dioxus/Sycamore via web-sys: still pure Rust source, gets layout, text, IME, a11y, scrolling, `backdrop-filter`
    and the benches for free; costs DOM overhead that today is small: ~10 Hz updates + a few per-frame transforms).
11. **Reactivity**: today Svelte 5 runes (`$state.raw` lists replaced whole, `$derived` caches, keyed `{#each}`) keep work to what
    changed. A retained Rust UI needs equivalent change tracking (signals, or generation counters on the mirror lists), else rebuilding
    80 components' trees per frame; an immediate-mode UI (egui) re-lays out everything each frame (fine for HUD sizes, costly for the
    job board, catalog, settings and the 1,251-line household creator unless virtualised/cached).
12. **Resilience**: an error boundary (UI failure → crash screen while the game stays savable) and a crash screen that does not
    depend on the renderer (DOM fallback for "drawing broke"/GPU lost).

### Hard in Rust, ranked
1. IME + text editing + clipboard (needs DOM input bridge). 2. Accessibility tree / Playwright benches (≈40 selectors, `getByRole`).
3. Variable-font text quality at 10–13 px (weights 550/650/750, hinting-free AA that matches Chrome). 4. The 80-component volume:
22.2k lines of `.svelte` (script + markup + scoped CSS) to re-express; the biggest single screens are CreateHousehold (1,251), ChooseHome (1,127), SettingsPanel (883),
JobBoard (780), CreateLand (752), ChooseHousehold (728), TownPanel (712). 5. Native widgets to rebuild: select dropdowns, colour picker,
range sliders, file picker, tooltips (197 `title`s). 6. Backdrop blur, shadows, gradients and SVG icons to match the look.
7. Scrolling feel (trackpad momentum) and smooth `scrollIntoView`.
Easy: the `.ts` modules (8.1k lines, nearly all pure), per-frame overlays, the controls trait, state structs, timers/debounces.
