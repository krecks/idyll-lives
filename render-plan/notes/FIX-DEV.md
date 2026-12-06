# FIX-DEV The pose bench pages, and the preview studios' colours

Branch `p5/dev-poses` (worktree `idyll-lives-worktrees/p5-dev-poses`), from `feat/render-rs` e5564bf41. Not a plan row:
FIX-SMALL's open points (notes/FIX-SMALL.md, D-03.md): `poses` / `poses-close` on the Rust client, and the creator
stage's colours. M3 Pro, Chromium 1248 headless on the real GPU (WebGPU), builds on this Mac (`cargo client-loader
--dev --bench`). TS pictures: this worktree's dev server (`render.mjs --shots --pages`), the Rust ones from the dev
bench build (`--client rs`). Pictures and logs (git-ignored): `bench-results/fd/` (`final/ts`, `final/rs`,
`final/compare.md`, `final/line.txt`; `rs1..rs3` the steps below).

**Result: accepted for (1); (2) cause found and fixed, the stage pair outside the line for shape, not colour (below).**

## 1. `poses` and `poses-close`

`crates/client/app/src/dev/poses.rs` (new), `?dev=poses`: `debug/poses.ts` ported.
- `stations()`: the TS's 135 stations in order (128 from a table of label, object, tag and words: `sit`, `lie`, `f`,
  a stage, `held=`, `plate=`, `walk`, `baby`, `asleep`, `alone`, `pair`, `tall`, `short`, the four scripts; then the 7
  socials). A table, not a `vec!` of builder calls: that literal overflowed the debug wasm's stack (`memory access
  out of bounds` in `stations`).
- `Spec::of`: `only` (label, object id or tag, exactly), `cols`, `gap`, `focus`, `alpha`, `beta`, `radius`, `manual`,
  `clip`, `strip`, `stage`, `bottom`, `top`, `hair`, `plate`, `ground=0`; unknown `only`/`focus` warn as `poses: …`.
- `layout`: the TS's grid (`Math.round` kept), objects as `ObjectPlacement`s, the actors with `slot_place` (sim-core's
  slots and places), the front tile or the place's own spot for standing uses, `inside` uses, pairs, babies, socials'
  partners. `sims`: the TS's looks (`look`), `look_at_stage` for `?stage` / strip rows. `row`: `writeSnapshot` (scripts,
  walking to and fro, held, plate, social anim, action index), 18 fields with Held and Plate.
- `Bench`: the game's `Characters` with the content (`build`, `build_props`), the strip's stage directions or `force`;
  `manual` runs its first 2 s in 1/30 s steps and stands (what `render.mjs`'s `prepare` does to the TS page).
- `lot_view.rs` `poses_page`: reads the content beside the page, each object's model as the lot builds it
  (`dev_model`, now shared with the clips page), placed at its footprint's middle at rest; lawn `#8E9A7A`, the orbit,
  the sun map's reach (half the lawn's diagonal), near 0.05; the TS's stage light (sun 3, sky 0.6, env 1, exposure 1.1).

Tests (`cargo test -p client --features dev --lib dev::`, 10 pass, 3 new): the 135 stations and `poses-close`'s 11,
the grid with the real content and the TS's rounding, a script's steps.

## 2. The creator stage's colours

Three causes, each measured (stage male / female; mean of 255, % pixels over 8):

| Step | stage | stage-female | previews | catalogue |
|---|---|---|---|---|
| FIX-SMALL | 7.08 | 7.97 | 2.98 | 3.52 |
| + the studios' other lights and contrast (`rs1`) | 7.92 / 18.95 % | 6.91 / 17.00 % | 2.76 / 7.39 % | 3.27 / 8.86 % |
| + the setting's shading, Classic (`rs2`) | 5.56 / 16.11 % | 5.01 / 14.08 % | 1.32 / 4.97 % | 1.51 / 5.46 % |
| + the sky's reflections (`rs3`, final) | **4.33 / 9.78 %** | **3.96 / 8.51 %** | **0.91 / 2.76 %** | **1.08 / 3.25 %** |

- **Look (the saturation).** Every studio drew `Shading::Soft` whatever the setting; today's studios draw
  `shadingFromSettings()`, Classic by default since 0.8.0 (and on the dev pages). Now the session's: `LotView.shading`
  (`?look=`, else the setting) into `Faces`, `Pictures` and `Previews` (bench/dev); the shell's setting into New
  game's `Faces`; the portrait and picture keys carry it, so a changed setting asks every picture again.
  `Shading` got `Default` (Classic, the setting's default).
- **Material (the darkness).** The studios' lots never had the sky file: no reflections, the built-in harmonics.
  Today's studios load `environment.sky` (`loadEnvironment`). Now `LotView` keeps the sky file it loads (`self.sky`,
  also given to lots built later) and hands it to `Studio::set_sky` / `ItemStudio::set_sky` (every model's lot takes
  it); New game's faces read it themselves before the residents (as today's portraits wait for it).
- **Lights.** The lit core takes up to 3 more directional lights from a studio (`FrameBlock::extra`, `frame.wgsl`
  `extra`, `lit.wgsl` `light_sun` adds them, no shadows, highlights per light; one uniform loop of 0 in the game) and
  the page look's contrast (`Lot::studio`, `post.set`'s `page: Option<contrast>`): the creator's fill 0.95 (no
  highlights), rims 2.8 and 1.5, contrast 1.08; the catalog's fill 0.9, rim 1.6, contrast 1.1. R-20's shortcut
  comments in `studio.rs` and `items.rs` are gone.

What is left on the stage (not colour): inside the figure the mean colour is now within 2-4 of 255 (TS 132/99/85, RS
128/96/83; it was 12-13 darker), and half the remaining difference is outline: pixels that are figure in one picture
and backdrop in the other (2.4 % of the frame): the head turned a little differently and the eyes looking aside on
the Rust stage (the stage's direction at the TS page's 4 s: today's `reactions.ts` and gaze are R-20's open points),
the beard's hair fringe and the collar's outline (the close-up body / hair cards on the stage).

## Measures: all 37 sets (`final/line.txt`, `final/compare.md`)

`render.mjs --client rs --shots --pages` makes all 37 (no WebGPU message, panic or page error); `cargo shots compare`
against the TS dev server's 37. Inside the line (mean ≤ 2, ≤ 5 % over 8): the 9 gallery close-up sets, characters-
builds, -creator, -creator-female, -game, -hair, -side, -tops, previews, previews-catalogue. Near it: `poses` 1.44 /
5.02 %, `poses-close` 1.68 / 6.19 %: of `poses-close`'s 6.19 %, 3.24 % is the four beds, where the quilt over a sleeper
(`blanket.wgsl`) has no quilting texture and the TS's shows the bed's pattern; the rest is 2.95 %. Unchanged from
FIX-SMALL (not this package's): characters (1.98 / 5.08 %), -close, -faces, -feet, -identity*, -skins, -heads, -hands,
-near, clips (labels), gallery-nature and gallery-objects (labels, `scale=adult`).

## Checks

- `rs-fit.mjs` **46 of 46 in the worker and 46 of 46 on the main thread**; `rs-newgame.mjs` passes (no WebGPU message).
- `cargo test -p client-render` all pass (238 + the rest), `client --features dev --lib dev::` 10.
- clippy `-D warnings --no-deps`: `client` wasm32 (none, `bench`, `bench,dev`), `client --features dev` native all
  targets, `client-render` and `client-base` all targets.
- Size: production `client.wasm` (`cargo client-loader`) 19.03 MB raw, 6.51 MB gzip -9 (budget 30 / 10); not
  measured against the base (FIX-SMALL's 18.41 / 6.44 was on an older `feat/render-rs`).

## Shared code touched (outside `dev/`)

`client-render`: `wgsl/frame.wgsl`, `wgsl/lit.wgsl`, `units.rs` (`StudioLights`, `set_extra`), `lot.rs` (`studio`),
`post/mod.rs` (`set`'s contrast), `preview/{studio,items}.rs` (lights, `set_sky`). `client-base`: `render_types.rs`
(`Shading: Default`). `client` app: `lot_view.rs` (`poses_page`, `dev_model`, the kept sky, the shading and sky into
the holders), `lot_view/{faces,pictures,previews}.rs`, `setup/faces.rs`, `shell_ui.rs` (one line), `dev/mod.rs`.
`tools/bench/README.md` row. RUST-PLAN.md, R-20.md, D-03.md not edited.

## Open points

- Stage: the head turn and gaze at 4 s, the beard fringe and collar (outline, R-20's reactions / close-up body).
- Sleepers' quilts lack the bed's quilting texture (`blanket.wgsl`; shows on `poses-close`, 3.2 % of its pixels).
- Poses page: `seats`, `beds` (with objects' clips held open) and labels not ported (said on the console).
- A portrait or picture drawn before the sky file came keeps no reflections until asked again (in the game the sky
  comes long before the residents' set, which the studios wait for).
