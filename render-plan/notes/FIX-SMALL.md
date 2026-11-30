# FIX-SMALL Small open points of P3, and D-03's missing dev pages

Branch `p3fix/small` (worktree `idyll-lives-worktrees/p3fix-small`), from `feat/render-rs` 7e3d8f502. Not a plan row:
the open points of `render-plan/p3-check.md` (town-day paving, the garden tree, the basement-22 lamp pool), D-03's
missing `render.mjs --shots --pages` sets, and FIX-P3-G's line heights. M3 Pro, Chromium headless on the real GPU,
builds on the M1 (`m1-wasm.sh`): the dev bench build while working, the release bench build for the final fits and
pairs. TS pictures: the release bench build of `three`'s cache (`bench-results/fs/tsdist`, `vite preview`) for
`render.mjs`, this tree's dev server for the dev pages, the fits and `rs-light.mjs` (no `--prod`: its build would run
`cargo client-loader` on this Mac; the dev server's pictures are 1 to 2 of 255 off the build's). Pictures and logs
(git-ignored): `bench-results/fs/` (`run.sh`, `final/` the last run, `base/` and `t2`/`t3` the steps).

**Result: partial.** Items 1, 2, 3 and 5 done (1 by finding the difference is the TS's); item 4: 35 of the 37 sets
produced and all 37 compared; `poses` and `poses-close` are not ported.

## 1. Town view by day: paved lots lighter than the TS's

**Cause: the TS's, not the Rust client's.** `town-day` is the menus' town (`bench.ts` `showTown`: the overview,
`pc/overview.ts`), whose paving (`pavingLayers(world, null)`) is laid flat at 0.006 m. On the village's land the
centre stands 0.6 to 1.65 m higher (`landscape.drawnAt` at the centre and round it: 1.65, 0.61, 1.38, 1.53 m), so the
TS's paving is under the ground and its places' courts, yards and the centre's stone show as lawn. The game's own town
map (`TownGroundMap`) is not laid there either: it follows the play camera's `townView.blend`, 0 behind the menus
(probed: `on: false`, blend 0, radius 24). The Rust client drapes the paving over the land, as the TS's game does.
In the game's town view (`town-centre-783-day`, `--scene village`) both draw the paving: **mean 2.30, 1.4 % over 16**
(TS release build). Not changed (a first try that dropped the town map in the Rust menus' town left the street's own
paving patchy and was reverted). `town-day` stays at 7.9 mean / 16.2 % over 16; the rest of it is trees and the TS's
small things on the lots. To fix on the TS side if wanted: `overview.ts` `pavingLayers(world, surface)`.

## 2. The garden tree and its shadows

**Cause:** the house plan's garden dressing (`HousePlan.shrubs`, `.trees`) was made and dropped: nothing placed the
shrubs along the foundation or the lot trees (`placeDecor`). **Fix** (`lot_view/house.rs` `add` returns the ground
storey's dressing split into species by `nature_decor`, `garden` places it): a template a species (shared with the
woods' templates), each copy turned and scaled as `placeDecor`, casting but the fallen petals, a placement of the
ground storey so it goes with the basement in view (`d.enabled = storey >= 0`). The birds live in it now
(`birds::habitat`'s garden row, `decor_plants`).

The village home itself has none: the TS's decor there is only its 14 fence hedges (probed `__renderer.decor`), which
the Rust street already draws. The shade p3-check took for the tree is the house's and the neighbours' (the same in
both now: `outside-18` 2.46 mean, `basement-18` 2.11, against the dev server). Checked with probe trees on the lot
(a temporary build, not committed): drawn, casting on the lawn, gone with the basement in view.

## 3. basement-22: a lamp's pool over the pit

**Cause:** `Street::set_light` shows every pool when the lamps come on, the viewed lot's share's too, also while that
share is hidden (`show_lot(false)`, the basement in view); `cut_lot`, which it calls next, skipped a hidden share. The
pool of the lot's porch lamp hung at ground height over the pit's corner. **Fix:** `cut_lot` hides the share's pools
while it is hidden. Test `the_lots_pools_stay_hidden_with_the_basement_in_view_when_night_falls` (the test town with a
porch; fails without the fix). `basement-22`: the pool is gone, mean 1.68, 0.4 % over 16 (the TS's pool on the
neighbour's porch is in both).

## 4. D-03's dev pages: 35 of 37 sets, all compared

New pages (`?dev=`, `crates/client/app/src/dev/`):
- **clips** (`clips.rs`, `lot_view.rs` `clips_page`): each model's moving parts as the lot's things build them
  (`contents::model_parts`, new, a wrapper of `model`), posed by `clipBench`'s rules (`object_motion::bench`, ported
  before) at `t`, laid out and framed as `clips.ts` (rows, outline middles, the radius grown until every part, at rest
  and open, is on screen), `pcStage`'s light for it (sky 0.6, sun (-0.45, -1, -0.35)) and lawn.
- **previews** (`previews.rs`, `lot_view/previews.rs` page mode): R-20's bench machinery asked for the TS page's eight
  seed looks (`look_from_seed` 1..8 × 7919) and the shop's things in id order (or `ids`), drawn into its atlases and
  laid over the page's background where `previews.html`'s CSS puts them (pure `cells`, tested against the TS
  picture); `stage=male|female` (`zoom`, `bald`, `hd`): R-20's `CreatorStage` with row 0, shown over its host's blue
  after the TS page's four seconds. The page loads the content (no game) and keeps no sun map (`noshadows`: an empty
  scene's sun map took the budget's heavy slot every frame and the pictures' jobs never ran); it asks frames while
  pictures are due (a still page draws none of itself).
- `render.mjs` waits on the previews page until its pictures are in (the title's `previews`).

`cargo shots compare` of all 37 (TS dev pages, Rust dev bench build; `bench-results/fs/final/pages/compare.md`):

| set | >2 / >16 | mean | note |
|---|---|---|---|
| gallery-broadleaves, conifers, drape, furniture, plain, shrubs, soft, trees, wood | 3.3–5.8 % / 0.8–1.9 % | 0.61–1.01 | within the line |
| gallery-nature, gallery-objects | 7.0 / 6.9; 17.2 / 15.8 % | 5.4; 7.9 | labels; `scale=adult` residents not drawn (D-03) |
| characters (19 sets) | 1.8–47 % / 0.3–19 % | 0.5–8.6 | as D-03 left them: game, side, tops, builds, hair, creator ≤ 2; faces, identity, close, feet 6–8.6 |
| clips | 18.7 / 7.7 % | 3.91 | labels and buttons; poses as the TS's (doors and drawers open alike) |
| previews, previews-catalogue | 7.5 / 7.2; 9.1 / 8.4 % | 2.98; 3.52 | headings and captions; the portraits' clothes more saturated than the TS's |
| previews-stage, -female | 18.1 / 17.8; 17.0 / 16.3 % | 7.08; 7.97 | same framing and pose; skin and clothes darker and more saturated (R-20's studio light) |
| poses, poses-close | 100 % | 117–118 | not ported: the page says "no dev page poses" |

## 5. Line heights (FIX-P3-G's open point)

Every TS `line-height` rule (34) looked up; carried over where the Rust screen has the element (`El::leading`, new:
the label's line as a multiple of its size): top bar's day and clock 1.1 (and the day line in capitals, as
`text-transform`), planner blocks' words and marks 1.2, item hover card and detail descriptions 1.35, the card's
price 16 px, town tags and the chosen pin 1.2, main menu title 1 and "where" 1.2, settings hints 1.4, credits' lead
1.5, Build mode's first tip 1.45, job board categories 1.25, New game's lede (1.4, two lines kept), hints, blurb and
summary 1.4, town name and home title 1.2. Already there: bubble 1.3, room tags 1.25, strip 1.25. No Rust counterpart
yet (left): the perf overlay's report note, the land palette's hint and keys, Choose home's card text, flats,
addresses and prices, the confirm row, the household creator, the town stage's lot labels, the town editor's list.
Checked: `rs-fit.mjs` pictures against `rs-p3b`'s TS ones (top bar the same height, the day line now in capitals);
`cargo test -p client-ui` passes (81).

## Checks

- `rs-fit.mjs` **46 of 46 in the worker and 46 of 46 on the main thread** (release bench build, final).
- Tests: `client-render` all pass (the new street test), `client-ui` 81, `client --features dev` dev:: 9 (new: clips
  layout and framing, previews spec and cells). clippy `-D warnings --no-deps` clean: `client` wasm32 (none, `bench`,
  `bench,dev`), `client` native `dev` all targets, `client-render`, `client-ui` all targets. Native `bench,dev` fails on
  `bench/mod.rs` `Wait` (large enum variant): not this package's code, there before.
- WebGPU: every page and fit in Chromium without a validation message or panic.
- Size: production `client.wasm` 18.41 MB raw, 6.44 MB gzip -9 (budget 30 / 10); not measured against the base.

## Shared code touched (smallest that worked)

`client-render`: `street.rs` (`cut_lot`), `contents.rs` (`model_parts`); `client-ui`: `kit/el.rs` (`leading`) and the
screens listed in 5; `client` app: `lot_view.rs` (garden, clips page, previews page's content and sun),
`lot_view/{house,birds,previews}.rs`, `dev/`; `tools/bench/render.mjs` (the previews wait), README row. RUST-PLAN.md,
p3-check.md and D-03.md not edited.

## Open points

- `poses` / `poses-close`: `poses.ts` (668 lines: ~170 stations of objects, slots, props in hand, babies, social
  pairs, scripts) not ported; the residents' sheet (`dev/characters.rs`) and `contents` are the pieces to build it on.
- The menus' town's paving: the TS's is buried (item 1); decide whether the TS's overview should be fixed or the
  Rust menus' town should follow it.
- The R-20 studio's colours (portraits and the creator's stage) are darker and more saturated than the TS's.
- Dev pages without text: headings, captions, labels.
- The previews page is framed for CSS pixel = canvas pixel; the clips page for a 16:9 canvas (`radius=` otherwise).
