# FIX-P1 The P1 gaps of the viewed lot (p1-parity.md "Most important differences")

Branch `p1/gaps` (worktree `idyll-lives-worktrees/p1-gaps`), on `feat/render-rs` 540c3295a. Not a plan row: the gaps
`render-plan/p1-parity.md` left open after P1. Pictures (git-ignored) in `bench-results/fix-p1/`: `sheet1/` (TS left,
RS right: `play-day`, `play-day-b`, `down-day`), `sheet-lamps/` (`village-night`, TS with `--down 1`), `rs-soft/`,
`ts-soft/` (the parity run's TS pictures, the same TS code), `gpu-before/`, `gpu-after/`.

## What was fixed, what was found

| Gap | Outcome |
|---|---|
| Stray neighbour wall on the plot's west edge | **Fixed.** The planner takes every wall on the view's outline (as the TS's does: there the neighbour's whole house hides it). `lot_view/house.rs` `add` now leaves out a wall or opening on the plot's outline with a room only on its outer side (the inner tile has no room, the outer one has). `play-day`, `up-day`, `down-day`: the free-standing wall is gone; the house's own walls and the east wall with its windows stand as in the TS. |
| Porch / stoop at the back door | **Fixed.** The viewed lot's share of `street.ts` (`SilhouetteSpec.dressingOnly`): the plot's `porches` and `porch_pieces` through the ported `HousePlanner::silhouettes`, its parts placed like the house's (cut streams: the canopy and posts go with their wall in the cutaway). `play-day-b`: the grey slab with its step where the TS has it; `play-day`: the red canopy over the side door, where the TS shows its corner past the neighbour's roof. |
| Resident on the stair landing | **Not a drawing fault; nothing changed.** Both clients show storey 0 (`storey_shown(level, 0)`, the same in both) and hide a resident whose level is 1, the same way. The TS's `play-day` resident (row 0) stands at (613.33, 555.33) at level 0; in the RS run the same row is still upstairs at (608.39, 553.61), level 1, with two others asleep upstairs, also hidden by the TS (rows 2 and 3, `visible` 0). The simulations are at different moments when the picture is taken: `diag=freeze` holds only the renderer's clock in both, the simulation runs on, and the TS's bench reaches its shot later (warm-up, settle). Unfrozen, the RS draws the resident on the landing beside the railing exactly as the TS does (`/tmp` check, `play-day` pose after 90 s), and in `village-night` the resident on the stairs is drawn. Matching sim time between the clients' benches is a bench/session question (G-10), not this package's. |
| Lamp shades not glowing | **Fixed.** `contents.rs` `model` builds `buildFromFile`'s glows (a `Kind::Glow` template a part with glowing pieces: the pieces whose override has `glow`, `glow_data`'s colour; `screen` by the override or the material's name) and fills `TemplateInfo.glows`; `Contents::build` places a copy a thing (hidden), and `Contents::apply` writes `LotObjects`' glow strengths (colour: the level; `extra`: `glow_extra(gain)`, `LAMP_GLASS` for a lamp's glass; hidden while unlit). `lot_view.rs`: `NoGlows` is now `LotGlows` (the lamps' `GlowLight` into `LotObjects::apply_glow`), and `apply_lighting` is called when the hour's lamp level changes (it was never called: the shades' level stayed 0). `village-night` 21 h: the floor lamp's shade 253, 235, 187 in the RS against 252, 234, 187 in the TS (mean of a patch of the shade). |
| The two plates 0.4 m off | **A TS fault; the RS is right; nothing changed.** Both clients get the same items ((609.61, 0.75, 548.5), (609.3, 0.75, 548.5), yaw π) and compose the same matrix. The TS's `ItemLayer` hangs from the world root (`lotContents.ts` 327: `new ItemLayer(app, root, …)`), which `setDatum` (`space.ts`) moves by −datum, while the lot's things hang from `lotRoot`, moved back by +datum. On the village lot the datum is −0.2 m: the TS draws every item 0.2 m above the table it stands on (`__renderer.lot.items` draws: entity chain `world` at y 0.2; `objectsRoot` chain `lot` −0.2 under `world` 0.2). From the play camera that reads as the plates further back. The TS's fix (one line: the items under `lotRoot`) is the owner's to take; the RS needs none. |
| Contact shading's shape | **Not done.** It is R-10's pass (a GPU pass of its own), and this package may not touch pass structure or the post chain (the parallel perf package owns them). |

## Shared code touched (smallest changes, for the merger)

- `crates/client/render/src/lot.rs`: `Lot::set_glow(placement, colour, extra, hidden)` (10 lines).
- `crates/client/render/src/contents.rs`: `Model.glows`, glow templates in `model`, their copies in `build`, the
  strengths in `apply`; module doc.
- `crates/client/app/src/main_loop/lot_view.rs`: `LotGlows` and `Glowing` in place of `NoGlows`; `apply_lighting` on
  a new hour's lamp level; `Contents::apply` after the lamps' frame.
- `crates/client/app/src/main_loop/lot_view/house.rs`: the neighbours' edges left out, the porches added.

## Measures

- House polygons of `reference.md` (Soft, residents on, TS: the parity run's production pictures): `ref-8` 1.97,
  5.2 % (before 1.97, 5.2 %); `ref-8-b` 2.19, 5.5 % (2.16, 5.4 %); `ref-8-up` 2.06, 4.7 % (unchanged). The fixes lie
  outside the polygons (the west wall, the porch) or at night (glows); `ref-8-b`'s +0.03 is the porch's slab edge.
- GPU, `render.mjs --client rs --scene village-night --scenarios orbit-night --presets medium --secs 8 --runs 3`
  (M3 Pro, 60 Hz): draws 243 → 247 (+4: the porch's trim, walls, roof; the glow), GPU frame 4.93 / 6.50 ms (avg / p95)
  before (the P1 head's `.rs` build) against 3.27 / 6.09 ms after. The difference is the run-to-run noise, not the
  change: what was added is one blended additive draw of a few hundred triangles over a few hundred pixels and a
  porch of a few hundred triangles; it cannot be told apart at this resolution. `gpu-budget.md` is not written yet.
- `cargo test -p client-render`: lib 132 pass + 4 ignored (new: `a_lamps_shade_glows`, its golden colour from
  `glowData` by `bun -e`); clippy `-D warnings` clean on `client-render` (all targets) and `client` (wasm32, `bench`);
  `cargo build -p client-render --target wasm32-unknown-unknown` and `cargo client-loader --bench` build.

## Open points

- **Porch lamps** (`lamps()` of `street.ts`: props, glow, pools) and a garage on the home lot (its door side needs the
  street's plot layout) are not drawn: `shortcut:` in `house.rs`; P2's street brings both.
- **Window glow and the garden's pools** stay unhooked in `LotGlows` (`set_window_glow`, `pools`: false), as R-07 left
  them.
- **The neighbours' wall filter** has no unit test of its own (a closure in the app crate's lot code, which has no
  native tests); `play-day`/`up-day`/`down-day` show it.
- **Sim time in the benches**: a pose's residents differ between the clients until both benches stop the simulation at
  the same tick (G-10 / D-01's `ticks`). Until then resident comparisons need the residents read out (as above), not
  pictures.
- **The TS items' datum** (above): if the owner fixes the TS, the plates match without an RS change.
- `village-night` is still made by hand (`scene.mjs --name village-night --hour 21 --seed 7`, 8.7 MB, not committed);
  its TS pictures need `rs-lot.mjs --client ts --down 1` (the TS opens on the sleepers' storey). `render.mjs`'s and
  `rs-lot.mjs`'s night poses frame the lot from different sides in this scene; compare within one tool.
- Firefox and Safari not run.
