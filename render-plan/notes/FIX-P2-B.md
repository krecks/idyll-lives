# FIX-P2-B Signals, birds, the overview

Branch `p2fix/signals-birds-over` (worktree `idyll-lives-worktrees/p2fix-signals-birds-over`), on `feat/render-rs`
0de50968f. Not a plan row: R-18's leftovers (its notes). Pictures and bench files (git-ignored) in
`bench-results/fixb/` (`shots/final` the 36 parity poses, `shots/{ts,rs}9` signals, `shots/{ts,rs}15` birds,
`shots/ts0` + `shots/rs6` the overview, `gpu4.log` the cost).

**Result: partial.** Traffic lights, garden birds, the overview camera and the menus' town are drawn; the signal and
bird pairs are inside the agreed difference. `town-day` (the menus' town) goes from 56.4 / 98.7 % to 6.03 / 20.3 %: still
outside (below). Parked rides are not drawn apart (below). Car doors and wheels: not done (optional, not cheap).

## What was built

- **Traffic lights** (`client-render/src/signal_draw.rs`, `SignalDraw`, `signal_parts`): R-18's `Signals` rule drawn.
  The model (`model.trafficLight`) and its far version load with the street's models (`lot_view/street.rs`: the key is
  added when the world has junctions) and come from `Street::model_meshes` (now `pub`). Each lens's glow is drawn apart
  (`glowApart`: the lens's faces again in its glow colour, `glow_data`), and the pedestrians' head (housing, walk,
  don't walk) from `pedestrian_head()`. All copies sit in one region of the side core. The poles are placed again only
  when the rule writes them, and the glows when a lamp changes. The glows are tinted by `Signals::glow` (day/night).
  Poles and housings cast with `street_shadows`. Heads stand on the land (`height_at`) less the pad.
- **Garden birds** (`app/src/main_loop/lot_view/birds.rs`): S-09's `Birds` with a `BirdView` (`BirdDraw`) and a
  `BirdAssets` over the manifest (`Manifest`). Each species' model is split into its five parts (`splitParts`:
  pieces by node name, the unnamed ones with the body). The parts are made with the street's models (the street's
  slots) as `key|k`. The rests are from `file.named` × the entry's space. What the birds write is queued and placed on the
  side core (`flush`). A part keeps its copies and moves them in place while the count holds. Habitat: the garden things
  outdoors (`outdoor_plants`), the street's copies of plant models (`Street::model_copies`, new), and the woods within
  `range` (`woods_near`). The birds are hidden in the menus' town. The blackbird on the hedge south-west of the home is
  where the TS has it, in the same pose (the placement is deterministic).
- **The overview camera and the menus' town** (`lot_view/overview.rs`, `Menus`): `cam=town` frames the main town's
  lots with S-port `OverviewCamera` (`bench.ts` `TOWN`: alpha 0.55, beta 1.32, zoom 1.55, cut). It is bounded to the
  land and its landscape ring, and drawn through `PlayCamera::apply_menus`. The camera is lowered by the street's pad,
  as the street and land are drawn; without that the picture was 1 px off near. In menus mode:
  - the street draws every chunk (`set_chunks(None)`: every lot dressed, as `overview.ts`);
  - the haze is `LandHaze::show` by distance (curtain always), set only when the radius or eye changes;
  - there are no town movers, no signals and no birds (the TS draws no world layer there).
- `?diag=nocars,nosignals,nobirds` are now known names (`frame.rs` `DIAGS`, `bench_flags.rs`: 28 → 31; `nocars`
  was a no-op before since unknown names are ignored).
- `tools/bench/render.mjs`: poses `birds-day`, `signals-day`, `signals-night`, `signals-night-b`.

## Shared code touched (for the merger)

- `street.rs`: `model_meshes` and `ModelMeshes` made `pub`; `model_copies` added.
- `lot_view.rs`: new fields (signals, birds, menus) with their wiring; the `cam=town` branch in `camera`; menus' haze
  in the ground block; `set_chunks(None)` in menus mode.
- `lot_view/street.rs`: the signal model and bird models are loaded with the street's; `street_world` is now
  `pub(super)`.
- `frame.rs` / `bench_flags.rs`: three diag names, and the diag test's count.
- `lib.rs`: `signal_draw`.

## Measures

Shots (Medium, 1920 × 1080, Soft, `nosims`; TS = production build of `three`'s `feat/render-rs`; mean of 255, % of
pixels over 8):

| Pose | RS vs TS |
|---|---|
| `signals-day` / `signals-night` / `signals-night-b` | 0.74, 0.6 % / 0.27, 0.1 % / 0.28, 0.1 % |
| `birds-day` | 1.01, 1.7 % (the blackbird on the hedge in both, same place and pose) |
| `town-day` (menus' town) | **6.03, 20.3 %** (was 56.4, 98.7 %) |
| the other 35 parity poses | unchanged to 0.01 (`shots/final`, `final.tsv`) |

GPU (`render.mjs --throughput --runs 4`, interleaved, Medium, `thread=main`; other agents' Chromium on the GPU, ±0.3):

| Scenario | frame none / without both | prepass | main |
|---|---|---|---|
| orbit-day | 3.30 / 3.32 | 0.29 / 0.30 | 2.03 / 2.01 |
| wide | 5.09 / 4.40 (overlapped) | 0.77 / 0.59 | 2.98 / 2.91 |

- On the budget's camera, nothing measurable. Wide adds about 0.18 ms of prepass and 0.07 ms of main: the 11 heads
  within 100 m as the full model, and the birds. The first runs were noisier: 6.61 against 4.52 wide in `gpu2`, before
  the move-in-place, with another agent's Chrome on the GPU.
- CPU: orbit-day 2.17 against 2.22 ms.
- wasm: `client` 11,039.6 KB against `three`'s 10,869 KB build of `feat/render-rs` (+170 KB, mostly S-09's birds now
  linked).
- Tests: `cargo test -p client-render -p client-logic`, `cargo test -p client --features bench`.
- clippy `-D warnings`: `client-render` + `client-logic` (native, all targets), `client-render` + `client` (wasm32, with
  and without `bench`).
- Every shot taken in headless Chromium's WebGPU (Dawn) with no validation error on the page.

## Different from the task

1. **`town-day` stays outside** (6.03, 20.3 %). What is left, by area:
   - The far woods' cards, rows 270–450: 7 % of the pixels. That is R-15's bake, and `p2fix/tree-cards` runs in
     parallel.
   - Lot paving: about 2.4 %. The TS overview shows none (`overview.ts` lays `pavingLayers(world, null)` flat, under
     the village's land, it seems). The RS draws its ground's paving. Not copied: it looks like a TS fault.
   - The TS overview's sun map: about 10 %. In the overview PlayCanvas fits its own map to the camera
     (`sunShadows.setOverview`), which gives wide, soft shadow halos round every house and tree shadows on lawns far
     off. The RS keeps its square.
   - The viewed house as the cutaway (R-05: `townWhole`).
2. **Parked rides are the street's things, not `parkedRides.ts`.** They are always at home, in the model's colours,
   and not hidden while ridden (P2-PARITY's `shortcut:`). What doing it right needs:
   - in the street source `look`, no vehicles;
   - the ride models loaded with the street's (near/far);
   - a draw over `world.objects` with `object_centre`/`placement_variation` (NEAR 45 m, FAR 320 m, chunks);
   - hiding by the residents' `ridden` and moving by `parked` (`client_scene::characters::residents` has both; `Life`
     needs accessors).

   The village has no painted rides, and with `nosims` + `freeze` nothing is ridden, so no parity pose differs. Left
   for P3, which brings riding.
3. Birds: there is no garden dressing of the viewed lot (the RS lot has none drawn) and no roof ridge (the roof is not
   drawn, R-05). Residents' heads and seed don't scare or feed them, and the wind's sway is 0 (`shortcut:` in
   `birds.rs`).
4. Signals: the poles are placed again (not moved) when the view reframes. That is cheap at the village's 11 heads;
   move them in place if a big town shows it.

## Open points

- `town-day`: an overview sun map that fits the camera (or its whole-town square), the paving question above, and the
  viewed house whole.
- `parkedRides.ts` port (above) with P3's riders.
- The wide prepass +0.18 ms: draw signals past `FAR_MODELS` from the camera (not its target) in the far version, or
  leave them out of the prepass.

## How to check again

```
cargo client-loader --bench   # web/: vite --port 5690; three/web/.assets/out on 5691 (CORS); TS prod build on 5692
bench-results/fixb/rs.sh <out> signals-day,signals-night,signals-night-b,birds-day,town-day
bench-results/fixb/ts.sh <out> <same>
python3 bench-results/fixb/metric.py bench-results/fixb/shots/<ts> bench-results/fixb/shots/<rs>
bun tools/bench/render.mjs --url http://localhost:5690 --client rs --presets medium --scenarios orbit-day,wide --scene village --throughput --warmup 12 --runs 4 --diags none,nosignals+nobirds --extra 'thread=main&opt=http://localhost:5691/'
```
