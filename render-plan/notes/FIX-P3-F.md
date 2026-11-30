# FIX-P3-F The basement in view

Branch `p3fix/basement` (worktree `idyll-lives-worktrees/p3fix-basement`), from `feat/render-rs` 9650a8afd. Not a plan
row: FIX-P3-A's open point ("the basement in view is drawn as the ground storey"). M3 Pro, Chromium 1248 headless on
the real GPU (Playwright 1.64.1), this worktree's own Vite server (port 5581), the dev profile bench build
(`cargo client-loader --dev --bench`); other agents' builds ran on the machine meanwhile. Pictures in
`bench-results/rs-basement*/` (git-ignored).

**Result: accepted** for the shape and placement (below); the agreed picture difference is not met, for reasons
outside this package (the brightness gap FIX-P3-E fixes, the garden's tree and cloud shadows the Rust lot does not draw
yet, the HUD).

## Cause

`LotView::storey` clamped the session's storey to 0 and up, so storey -1 was drawn as the ground; and nothing for a
basement was built or wired: the house was built from the ground up only, the things and items of storey -1 were left
out of the lot (`plan` and `shown_items` with the top storey's view), the stairs down left the ground's floor whole, no
pit, `RoomsBlock::set_dig` / `set_under_light` had no caller, `ground_dig` was a `later` row nobody drew, the lamps were
told `basement: false`, and the veil rule was "above the view" (`k > storey`), which a view of -1 cannot express.

## What is fixed, how (as the TS: `buildLot`, `buildPit`, `applyStoreys`, `applyDig`, `applyUnderLight`, `lamps.ts`)

- **Storeys** (`lot_view.rs` `storey`, `show_storey`): the session's storey down to `lowest_storey(world.basement)`.
  The veils follow `storey_shown` (the basement alone, or the ground up to the view) for the house, the things and the
  pit; still no build on a switch.
- **The house** (`lot_view/house.rs` `add`): the basement storey built too when it has walls (`StoreyBuild { upper,
  basement }`, covered everywhere, placed 2.8 m down); `stairwells` now opens the ground's floor over stairs down. In a
  world with basement rows: the **pit** (`pit`, `buildPit`: soil floor 2.83 m down and earth walls faced both ways,
  `PIT_MARGIN` 0.3 m past the plot, `material.soil` with the TS's vertex colours, casting) on storey -1, and a
  **shaft** round each flight of stairs down (`stairs_down`, margin 0) on storey 0.
- **Things and items** (`client-render` `contents.rs`): built for every storey, the basement's too (`Every`, a view
  wrapper; `client-scene` `LotView::every_storey`, a default method, one `||` in `plan`); `contents::shown(k, down,
  view)` keeps a flight of stairs down shown from the ground up (`plan`'s `down` rule); Build mode's pick boxes use it
  (`Thing::down`); Build mode's previews on the basement are built `basement: true`.
- **The dig** (`Lot::set_dig`, `lot_view.rs` `dig_rect`): over the pit with the basement in view, over the flights of
  stairs down from the ground up, else off. Dug: the big world's terrain tiles and slabs (`FLAG_DIG`; the `ground`
  row now always tests `dug`, beside the pads' discard it already had; the unused `ground_dig` row is gone), the
  small world's lawn mesh (`stand_lawn`/`stand_pads` with `DIG`, flags in the lawn block; `stand_ground_dig` gone),
  the grass blades (`grass.wgsl`: a dug blade is the point under the ground the culled ones are), the water whole
  (`water.wgsl`, after its reads), the plants inside the rectangle veiled (`Plants::dig`). The small world's flat
  stand-in under the lawn is laid a storey lower (under the pit's floor) instead of being dug.
- **Light underground** (`rooms.rs` `under_light`, called each frame in `Lot::draw`): the TS's shares (basement 0.35
  of the fill and environment as seen, lifted to noon's brightness at night up to 12×; windowless rooms 0.12).
  `Post::underground`: the moonlight grade at 0.3 and the bloom full. The lamps: `Levels::storey` and `Night::basement`
  set (down there every light is on by day too); room mask and lamp rows for the basement alone (`k0` -1).
- **The lot's share of the street** (porch, garage, the lot's fences and hedges) hidden with the basement in view
  (`Street::show_lot`, `showLot`), the cutaway re-applied when it shows again.

## Measures

Pairs (`tools/bench/rs-basement.mjs`, new; README row): the generated basement house (`?state=generated-basement`,
written by the sim's generated-houses test with `DUMP_STATES=1`) loaded and saved by the TS, continued by the Rust
client, both paused at one pose, 1600 × 900, `cargo shots compare`:

| pair | before (mean, >2 / >16) | after |
|---|---|---|
| the basement in view | 20.35, 80.0 % / 48.0 % (ground storey drawn) | **3.93**, 56.3 % / 7.5 % |
| the ground storey over it | 5.81, 60.4 % / 14.4 % (floor whole over the stairs down) | **5.56**, 60.6 % / 13.9 % |

Village (big world, no basement walls on the home, `--bench village`): the basement view 10.35 mean, 51.4 % / 9.8 %
(before: the ground storey drawn; first try of this fix: the sea's sheet under the land filled the pit blue, then
fixed). Same shape as the TS in all three: the pit, its walls, the dug lawn edge, the house above gone, the stairs and
railings, the lamps lit by day. What still differs: overall brightness (FIX-P3-E's), the TS's garden tree and its
cloud shadows (not drawn on the Rust lot, before too), grass blades' placement, HUD (portraits, widths).

Storey switching stays a veil switch, no lot built: PageDown to the basement 3 to 21 ms worker (4 ms main thread),
PageUp 9 to 34 ms (dev profile, key to the session hook, polled every 5 ms); `rs-storeys.mjs` PageDown/PageUp 10/13 ms
worker, 27/36 ms main.

## Checks

- `rs-fit.mjs` **46 of 46 in the worker and 46 of 46 on the main thread** (dev bench build).
- `rs-storeys.mjs` 15 of 15 in both thread modes; `rs-basement.mjs` all (8) in both, and `--bench village` (6).
  No WebGPU validation message or panic in Chrome in any.
- Tests: new `rooms::tests::the_basement_keeps_a_soft_fill_by_day_and_by_night`,
  `contents::tests::stairs_down_show_from_the_ground_up_and_in_the_basement`, and a dig step in
  `plants::tests::placed_in_a_lot_and_hidden_by_square` (veiled inside, kept veiled when the square shows, as before
  once lifted). `cargo test -p client-render` (230 lib + its test files), `-p client-scene` 613, `-p client-game` 49,
  `-p client --features bench` 5: all pass. clippy `-D warnings --no-deps` clean on `client-render`, `client-scene`,
  `client-game` (all targets), `client` (native with `bench`, wasm32 with and without). `cargo client-loader --dev
  --bench` builds.

After merging `feat/render-rs` ac3c814b0 (FIX-P3-G, G-08; no conflict): clippy as above on `client-render` and
`client`, `client-render` and `client-scene` tests pass, `rs-basement.mjs` all 8, `rs-fit.mjs` 46 of 46 on the main
thread and in the worker (its first worker run failed once on "the speed key 2 moves `.speeds
button[aria-pressed]`", passed 46 of 46 run again: a flake of the HUD's speed check, not of this package).

## Shared code touched (smallest that worked)

`client-scene` `objects.rs` (`LotView::every_storey`, default false); `client-render`: `contents.rs`, `lot.rs`
(`set_dig`, under light a frame), `rooms.rs` (`under_light`, `DIG_BELOW`), `post/mod.rs` (`underground`),
`street.rs` (`show_lot`), `plants.rs` (`dig`), `ground/mod.rs` and `lawn.rs` (dig flags), four WGSL files;
`tools/bench/rs-basement.mjs`, README row. `RUST-PLAN.md`, `p3-check.md`, `p3-fit.md` not edited.

## Open points

- The **pads' stone edges** (big world, `Kind::Opaque`) and any other `surface.wgsl` draw are not dug: on sloped land
  a pad's edge round the plot could stand in the pit's margin. Not seen on the village (flat pad).
- **Town view**: the TS turns the dig off there and shows the house whole from the ground up; neither is done (the
  town view's whole house was FIX-P3-A's open point too).
- **Cars and parked rides** standing on the pit (`cars.hideOn`, `parkedRides.hideOn`) are not hidden; no garden
  dressing exists on the Rust lot to hide (`placeDecor`), nor garden pools / window pools (`gardenPools`) to switch.
- Windowless rooms upstairs still unmarked (`Scene::dark`, H-03's): their under-light share is set now but unread.
- `Plants::dig` veils by the instances' ids at the time: a regrow of the plants while the basement is in view would
  bring new copies back into the pit until the next storey switch.
- Not run: the release profile, Firefox, Safari; a basement house in a big world (none in the bench saves; the
  generated state is a small world).
