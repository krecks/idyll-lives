# P2 parity: the village, both clients

## The re-check after the fix packages (2026-11-30, `feat/render-rs` f183b5a02)

FIX-P2-A (movers, stutter, `bench=bigworld`), FIX-P2-B (signals, birds, the menus' town), FIX-P2-C (the woods' cards
baked on the GPU) and FIX-P2-D (the GPU budget, partial) all merged. Same set-up as the milestone check below
(release bench build, Chromium 1248 headless, M3 Pro, 1920 × 1080, WebGPU, Soft, `nosims`, TS production build), both
clients shot again, the 36 poses in the milestone's order (`bench-results/rs-p2/shots.sh`), plus Low and High for
the six play and wide poses and FIX-P2-B's four signal and bird poses. Pictures, sheets, numbers and the benchmark
(git-ignored) in `bench-results/rs-p2b/` (`compare.md`: before / TS now / rs at P2 / rs now).

- **Medium: 35 of 36 inside** (P2: 29). The five woods poses are in (`town-centre-783-day` 2.42 → 1.00, 11.7 → 2.9 %;
  `-900-day` 2.52 → 0.98; `-400-day` 1.62 → 0.98; `-783-dusk` 1.18 → 0.54; `town-home-400-day` 1.89 → 0.96); the
  rest within 0.04 of P2. Out: `town-day` 5.96, 20.1 % (P2 56.4, 98.7 %).
- **Low and High** (play and wide, new): 11 of 12 inside; Low `play-day` 1.31, 5.3 % (pixel share just over).
- **Signals and birds**: `signals-day` 0.74, `signals-night` 0.27, `-night-b` 0.28, `birds-day` 1.02, inside.
- The milestone check's "far residents white" is withdrawn (FIX-P2-A: they were plants, steps and the fountain's
  extrapolated vertex colours; fixed in `surface.wgsl`).

Seen on the sheets, new or still there:

- **A piece of the home lot's side path is missing** (`play-day-b`, `ref-8-b`, every preset; in the P2 pictures too):
  the hexagon path from the side slab to the lawn is not drawn for its first metre or two, where the house's shadow
  lies on it; the front path beside it is whole. Not looked into (the ground map's path strokes, `ground/paths.rs`, or
  the lot's paving).
- `town-day`: the overview's picture is offset (the town hall and its square sit up and right of the TS's) beside
  FIX-P2-B's list (lot paving, its sun map, the viewed house whole).
- Low: the hedges' tops are flat and darker than the TS's (`play-day-b`).
- By day the street lamp's glass reads pale green in rs, grey in the TS (`birds-day`).
- Still as before: roofs' shingles flatter close up, the viewed house's window glow at night (`street-night`), no
  gate swings, cars whole.

GPU (Medium, `--throughput`, `thread=main`, release, median of 2, GPU otherwise idle): **2.94 / 3.12 / 4.14 ms**
(day / night / wide; P2 3.03 / 3.21 / 4.37) against 2.4 / 2.7 / 2.6. Main 1.83 / 1.85 / 2.69 (budget 1.30), compute
0.38–0.40 (0.25), prepass 0.24, wide 0.54 (0.18). Town view at 783 m, High: 8.67 ms (≤ 9), 2,829 draws (≤ 250).

| Area | P2 met (re-check) |
|---|---|
| Street | **yes** (all street, play, up, ref, day poses inside on Medium, High and Low but Low `play-day`'s 5.3 %; open: the side path's missing piece, shingle relief, the viewed lot's window glow, gate swings, parked rides) |
| Land, grass, water, sky | **yes** |
| Woods | **yes** (the cards in the town view inside on every pose; was no) |
| Cars | **yes** within the line (whole: no doors, wheels, tilt or contact shadow) |
| Signals | **yes** (was no: drawn, three poses inside) |
| Birds | **yes** (was no: drawn, `birds-day` inside) |
| Streaming | **yes** (roam 119.5 fps, GPU 4.32 / 3.96 ms against the TS's 4.59 / 4.58) |
| Town view 783 m | **yes** for the picture (day, dusk, night inside) and the time (8.67 ms); **no** for the batches (2,829 against 250) |
| Overview | **no** (built, but 5.96 / 20.1 % against the line; P2-GPU: 3.59 / 9.9 %, the rest is mostly the lots' paving the TS overview lays under its land, notes/P2-GPU.md) |
| GPU budget | **no** (2.94 / 3.12 / 4.14 against 2.4 / 2.7 / 2.6; P2-GPU: about 0.05 to 0.1 ms less, where the time goes in notes/P2-GPU.md) |

**P2 is not met**: the overview's picture, the GPU budget and the town view's batch count. Everything else is.

## The milestone check (2026-11-29, `feat/render-rs` 2ae76f090)

Every P2 package merged, release bench build, Chromium 1248 headless, M3 Pro, 1920 × 1080, Medium, WebGPU, Soft,
`nosims`; TS the production build. 36 poses (the 27 below, `up-dusk`, the town view over the centre at 150 m day and
night, 400 m dusk, 783 m day / dusk / night: `town-centre-783-*`, new in `render.mjs`, and the overview `town-day`,
`cam=town`). Pictures, TS | RS sheets and the numbers (`metric.tsv`) in `bench-results/rs-p2/shots/` (git-ignored);
the benchmark in `bench-results/rs-p2/compare.md`. The 27 poses of the second round give the same numbers but two town poses
(`town-centre-400-day` 1.79 → 1.62, `town-centre-900-day` 2.56 → 2.52; not looked into).

**29 of 36 inside the agreed difference.** Outside: `town-centre-400-day` (1.62, 6.7 %), `town-home-400-day` (1.89,
8.3 %), `town-centre-783-day` (2.42, 11.7 %), `town-centre-783-dusk` (1.18, 5.2 %), `town-centre-900-day` (2.52,
12.5 %): the far woods' cards; `town-day` (56.4, 98.7 %): the overview is not built (rs draws the play camera).
Inside, new: `town-centre-150-day` 0.86, 2.0 %; `-150-night` 0.45, 0.6 %; `-400-dusk` 0.88, 2.7 %; `-783-night`
0.99, 3.4 %; `up-dusk` 0.59, 0.5 %.

Seen on the sheets, beside the known list below:

- **Every far resident (the town view's movers) is drawn white** (255, 253, 250 by day and by night: a 1 px dot at
  400 m, 2 to 3 px at 150 m; by night a bloomed square, `town-centre-150-night` in the park by the picnic table). The
  TS draws them lit (105, 104, 169 by day, 29, 38, 62 by night). Its albedo is right (`?diag=albedo`: 173 grey, the
  seeded-look grey, `shots/rs-albedo`): it is the shading of `TownView`'s mover draw (`object` pipeline, the town's
  material row 1), not the colour. Too small for the numbers; new, open (R-18).
- The viewed house at 150 m is the cutaway (its rooms show from `town-centre-150-day` and `town-home-150-day`; known,
  `townWhole`), larger than the 0.3 % counted at 400 m.
- At night the viewed house's living-room window (`sky-night`, `street-night`) and some neighbours' lit windows in
  the town view (`town-centre-150-night`: the hall by the park) do not glow in rs (known: `set_up` has no caller).
- Roofs' shingles flatter in rs close up (`day-east-13`; known).
- No signal heads or birds in any rs picture; the village's lit junctions are off the shot poses' centres, so the TS
  shows none large enough to compare either.

| Area | P2 met |
|---|---|
| Street | **yes** (all street, play, up, ref and day poses inside; open: shingle relief, viewed lot's window glow at night, gate swings, rides at home) |
| Land | **yes** |
| Grass | **yes** |
| Woods | **no**: near and in the play view yes; the cards in the town view by day outside the line (5 poses) |
| Water | **yes** (3 poses, 0.47–0.84) |
| Sky | **yes** (day, dusk, night) |
| Cars | **yes** within the line (drawn whole: no doors, wheels, tilt or contact shadow) |
| Signals | **no** (not drawn) |
| Birds | **no** (not drawn) |
| Streaming | **yes** as measured (roam at 119 fps, GPU as the TS's); not shot while moving |
| Town view 783 m | **no** by day and dusk (cards; white movers); night yes; GPU 8.58 ms High (≤ 9 met), 2,814 draws (≤ 250 not met) |
| Overview | **no** (not built) |
| GPU budget | **no**: 3.03 / 3.21 / 4.37 ms against 2.4 / 2.7 / 2.6 (throughput, Medium) |

**P2 is not met**: woods' cards, signals, birds, the overview and the GPU budget.

# Second round (2026-11-29, `p2/parity`)

Milestone P2 (RUST-PLAN.md 8.1): "street, land, grass, woods, water, sky, cars, signals, birds, streaming, town view,
overview". Checked on `p2/parity` (3a0bb1db8: `feat/render-rs` 6052561c0, every P2 package merged, with this
package's fixes), release bench build (`cargo client-loader --bench`), Chromium 1248 headless, M3 Pro, 1920 × 1080,
Medium, WebGPU, Soft, `nosims`. The TS side is the production build (players' textures, `reference.md` "Which TS
build"). Pictures and bench files (git-ignored) in `bench-results/p2-parity/`: `ts`, `rs1` (before this round),
`rs-final`, `sheet-final` (TS left, RS right), `diff-rs10`, `gpu-final*`.

**24 of 27 pictures are inside the agreed difference** (mean ≤ 2 of 255, ≤ 5 % of pixels over 8, whole picture;
23 before this round, 18 before R-15 and R-18). The three outside are the town view by day at 400 and 900 m, by the
far woods' cards texel by texel. **The GPU budget is not met**: 3.03 / 3.21 / 4.3 ms (day / night / wide) against
2.4 / 2.7 / 2.6. Not drawn at all: traffic lights, birds, the menus' town (`cam=town`), lot highlights, ghosts.

## How

```sh
# web/: vite --port 5490; web/.assets/out (cargo assets) served with CORS on 5491
P=day-east-13,day-east-16,day-north-13,play-day-b,play-day,play-dusk,play-night,ref-8-b,ref-8,ref-8-up,sky-day,sky-dusk,sky-night,street-day,street-night,town-centre-400-day,town-centre-900-day,town-home-150-day,town-home-400-day,town-home-400-night,up-day,up-night,water-day,water-dusk,water-low,wide-day-0,wide-night-45
bun tools/bench/render.mjs --url http://localhost:5490 --client rs --shots $S/rs-final --scene village --poses $P --presets medium --headless --diags nosims --extra 'look=soft&opt=http://localhost:5491/'
bun tools/bench/render.mjs --prod --assets prod --client ts --shots $S/ts --scene village --poses $P --presets medium --backends webgpu --headless --diags nosims --extra look=soft
cargo shots sheet --out $S/sheet-final --name ts --name rs $S/ts $S/rs-final
```

The numbers: the mean of the absolute difference over every channel, and the share of pixels whose largest channel
difference is over 8 (a short script; `cargo shots compare` counts over 2 and over 16). `--scene village` matters
for the `town-*` poses (without it they wait for scenes that are not in the tree).

## Numbers (whole picture; mean of 255, pixels over 8)

| Pose | Before this round (6052561c0) | Now | Inside |
|---|---|---|---|
| `day-east-13` | 1.73, 4.3 % | 1.67, 4.1 % | yes |
| `day-east-16` | 0.93, 1.0 % | 0.87, 0.8 % | yes |
| `day-north-13` | 1.14, 2.2 % | 1.09, 1.9 % | yes |
| `play-day-b` | 1.34, 2.0 % | 1.16, 1.4 % | yes |
| `play-day` | 1.28, 4.0 % | 1.04, 2.5 % | yes |
| `play-dusk` | 0.79, 1.4 % | 0.60, 0.5 % | yes |
| `play-night` | 0.73, 1.2 % | 0.62, 0.7 % | yes |
| `ref-8-b` | 1.08, 1.9 % | 0.92, 1.4 % | yes |
| `ref-8` | 0.98, 2.2 % | 0.80, 1.3 % | yes |
| `ref-8-up` | 0.97, 2.1 % | 0.80, 1.2 % | yes |
| `sky-day` | 1.58, 5.2 % | 1.30, 3.5 % | yes (was no) |
| `sky-dusk` | 1.03, 1.9 % | 0.79, 0.8 % | yes |
| `sky-night` | 0.96, 1.5 % | 0.81, 0.8 % | yes |
| `street-day` | 1.27, 2.1 % | 0.98, 1.3 % | yes |
| `street-night` | 1.23, 1.9 % | 1.10, 1.4 % | yes |
| `town-centre-400-day` | 2.04, 8.1 % | 1.79, 7.1 % | **no** |
| `town-centre-900-day` | 2.63, 12.7 % | 2.56, 12.6 % | **no** |
| `town-home-150-day` | 1.00, 2.4 % | 0.88, 1.5 % | yes |
| `town-home-400-day` | 2.22, 9.5 % | 1.89, 8.3 % | **no** |
| `town-home-400-night` | 0.83, 2.4 % | 0.71, 1.8 % | yes |
| `up-day` | 1.28, 4.0 % | 1.03, 2.5 % | yes |
| `up-night` | 0.76, 1.3 % | 0.66, 0.8 % | yes |
| `water-day` | 0.84, 1.5 % | 0.84, 1.5 % | yes |
| `water-dusk` | 0.47, 0.7 % | 0.47, 0.7 % | yes |
| `water-low` | 0.87, 0.5 % | 0.84, 0.5 % | yes |
| `wide-day-0` | 0.76, 1.2 % | 0.66, 1.0 % | yes |
| `wide-night-45` | 0.57, 0.6 % | 0.51, 0.4 % | yes |

## Fixed in this round

- **The depth pre-pass drew the land, the lawn and the plants** (`lot.rs`): the TS leaves them out of the depth its
  contact shading is made from (`post.ts` `withoutContact`: the terrain under the grass, the blades, every plant
  finish). With the ground in it, nothing shaded a fence's foot as the TS does (every picket's lower 12 cm, all
  over `sky-day`, `play-day`, `ref-8`). Now the pre-pass has the opaque, cut-out and house kinds only; it is also
  shorter (below).
- **The other lots' gates were not drawn** (`street.rs` `town_gates`): the street's chunks leave every gate to the
  game (`buildWorld`'s `townGates`). Planned shut on their lots' pads, a mesh a 32 m square.
- **The viewed lot's hedges had the street's stretch** (one scale along, another up): the TS draws them at one
  scale every way (`placeDecor`). Every second hedge piece of `sky-day` had its tufts elsewhere.
- **The far residents were not the town view's movers** (`lot_view/residents.rs` `far_people`): each resident out
  of doors whom the near drawing leaves out is a figure (and a bike under a rider), as `updateTownMovers`.
- **The bench's freeze did not stop the simulation** (`lot_view.rs`): the TS's sets the game's speed to 0; the Rust
  client's taxis and cars drove on between the poses of a run.
- **A tree's card was chosen tree by tree at 250 m from the eye**; the TS chooses by a model's copies in a square
  (the box round them: its middle less its reach across 250 m from the eye, `frameImpostors`). In the village the
  squares are sectors round the town, hundreds of metres across: the TS drew trees where the Rust client drew
  cards (`town-home-400-day`'s nearer woods: 29 % of their pixels over 8, now 3.5 %). `plants.rs` `Cell`; the LOD
  chain (two empty meshes, a slot more a mesh and a card) is gone.
- **A street model drew its far version far off whenever it had one**; the TS only where the model is drawn group
  by group (copies in more than one group, a mesh of 36,000 triangles or more over them all, `instances`'
  `farWanted`): a model of few copies (the blossom trees of `town-home-400-day`) is its full model everywhere. `street.rs` `regroup`, chosen again
  as groups stream.
- **Bikes and scooters on other lots** are drawn (by the street, as any thing there: a shortcut, below).
- **Contact shadows are in the haze and pulled towards the eye by their slope** (`overlay.wgsl`; the TS's unlit
  black takes the fog, `slopeDepthBias` -2).

## Remaining differences, by area

| Area | Differs (how, where seen) | Whose |
|---|---|---|
| **Woods' cards** | Texel by texel in the town view from 400 m: in the zone where the TS draws cards (24 % of `town-home-400-day`) 23.5 % of pixels are over 8, 5.7 % of the picture (the TS's own cards against its own trees there: 51 %). The Rust cards are a CPU bake per vertex (the map's mean colour, no normal map, the ARM map's mean), the TS's a GPU bake with the game's shaders; Rust cards are about 4 of 255 darker and more contrasty. Only the same bake (the lot's pipelines drawn into the layer, or T-04's offline tool) can meet the line. Tried and dropped: the cards without the blend between sides (worse: 14.0 %), the nearer mip level (worse: 9.1 %), the colour maps read texel by texel (no change in the village, where every woods tree is a far version; +0.9 s of load) | R-15, T-04 |
| **Woods' cards** | A full model's leaf cards (cut-out) are baked as whole quads: a card of a near-woods tree (none in the village) would be a blob | R-15 |
| **Woods** | A model whose heaviest mesh is under 36,000 triangles over its copies has no cards in the TS; counted here by material row (the TS: by mesh): could differ for a model near the line (none seen) | P2-PARITY |
| **Town view** | The viewed lot's house is the cutaway's ground storey; the TS shows it whole, roof on, past 120 m (`townWhole`): 0.3 % of the 400 m pictures | R-05 / R-18 |
| **Town view** | ~~A dark line along road edges where the TS has a blue-grey one (1 px, both kerbs, every road: by an estimate 1.5 % of the 400 m pictures; in the albedo view black against blue-grey).~~ **Fixed (P2-GPU, 2026-11-30):** it was the contact shadows' haze after all. The TS's `contactShadow` material has `GAME_LOOK` off, so it keeps PlayCanvas's own `fogPS` (by the depth along the view, from the eye, the factor as it is) where the Rust shader used the game's haze, which starts far out in the town view; `overlay.wgsl` now has PlayCanvas's. `town-centre-400-day` 0.98, 2.9 % → 0.88, 2.1 %; `-150-day` 0.85, 2.0 % → 0.79, 1.6 % | — |
| **Town view** | The residents' figures are grey where the look is drawn from a seed (the town's own residents) or is a vendor's: `Seeded` looks are not ported | P3 |
| **Town view** | Faint mowing stripes on paved squares and parking stripes in the TS (the town ground map), not in the Rust picture | R-13 |
| **Street** | Siding's grooves and roofs' shingles show less relief close up (`sky-day`, `day-east-13`): thin dark lines in the TS, fainter here; same maps, sizes, anisotropy. Not found (two rounds) | open |
| **Street** | A 1 px strip at a kerb's top seen from the pavement side is darker in the TS (`sky-day`: 100 against 120 to 160 of 255) | open |
| **Street** | Rides on other lots stand at home while ridden, in the model's own colours, not where a rider left one out (`parkedRides.ts` not ported: the street draws them) | P3 |
| **Street** | No gate swings | P3 |
| **Street** | The viewed lot's windows do not glow by its rooms' light at night (`street-night`: the living room's window); `set_up` (who is up next door) has no caller | R-07 / R-17 |
| **Cars** | Whole, no doors, wheels, tilt or contact shadow (the dark under a parked car, `sky-day`) | R-18 |
| **Signals** | Not drawn (rule ported and tested; no pose of the set shows one) | R-18 |
| **Birds** | Not drawn (`sky-day`: one on the hedge in the TS) | R-18 |
| **Overview** | The menus' town (`cam=town`) draws the play camera; highlights, step-2 ghosts, the use overlay on the GPU: not built | R-18 |
| **Grass, land, water, sky** | Inside the line on every pose that shows them; the Rust picture is 0.2 to 1.2 of 255 lower in blue than the TS on average (every pose) | — |

## GPU budget (`gpu-budget.md`): not met

Medium, full clock (`--throughput`, `thread=main`), release build, median of 2 runs (`gpu-final`), machine load 2.5
to 6 from other agents; own time by pass:

| scenario | budget | frame | compute | prepass | contact | main | bloom | present |
|---|---|---|---|---|---|---|---|---|
| orbit-day | 2.4 | **3.03** | 0.38 | 0.24 | 0.32 | 1.94 | – | 0.11 |
| orbit-night | 2.7 | **3.21** | 0.39 | 0.24 | 0.32 | 1.95 | 0.16 | 0.11 |
| wide | 2.6 | **4.38** (4.25 in the toggles' session) | 0.40 | 0.58 | 0.33 | 2.89 | – | 0.11 |

Pass budgets: `compute` 0.38 against 0.25, `prepass` 0.24 (wide 0.58) against 0.18, `main` 1.94 (wide 2.89) against
1.30. Under the TS village's 5.0 in all three.

By toggle (one session, `gpu-final-toggles`; frame ms):

| | orbit-day | wide |
|---|---|---|
| none | 3.00 | 4.25 |
| `nograss` (the lawn's blades) | 2.67 (−0.33, all `main`) | 4.21 |
| `noao` (pre-pass and contact) | 2.60 (−0.40) | 3.55 (−0.70) |
| `nofarwoods` | 3.03 (compute −0.04) | 4.18 (compute −0.05) |
| `nocars` | 3.04 | 4.26 |

What this round changed: the pre-pass without land, lawn and plants (0.31 → 0.24 in the play view against the
last round's table); the cards without their LOD chain (the far woods' share of `compute` 0.04 to 0.05, 0.06
with the chain; R-15's 0.16 was `nonature`, which switches the lawn's cull off too). What it added, as the TS draws it: the rides and gates on other lots, and full models for the
street's models of few copies (the wide view: pre-pass 0.50 → 0.58, main 2.64 → 2.80 between two sessions of this
round). Tried and dropped: the cull's dispatches a row a view that is on (10 views, 8 off: no change, 0.35 against
0.36).

**The town view at 783 m, High** (RUST-PLAN.md 7: ≤ 9 ms, ≤ 250 batches; `gpu-final-town`, median of 2):
**8.47 ms** with cards (R-15: 11.65), 13.82 with `noimpostors`, 6.99 with `nonature`; no pre-pass or contact pass
there (R-18). 2,761 draws (R-15: 5,700): the time is met, the batches are not (the street's groups a 32 m square).

Where the budget goes, largest first: the scene pass over the lot's own 0.77 (land's shader on half the picture,
the street's props and houses, the blades 0.33); contact shading with its pre-pass 0.40 to 0.70; the wide view's
model copies at full detail within 100 m of the target (as the TS: far versions only past it). None is a small
cut: the blade worked out once in compute (R-14's open point), the land's maps read behind fewer branches, cluster
pulling or far versions by the eye's distance for the street's models.

## Verdict per area (P2: at parity against the agreed difference)

| Area | Met |
|---|---|
| Street | yes (close-up relief, kerb lines open; rides and gates still) |
| Land, grass, water, sky | yes |
| Woods | yes near and in the play view; **no** as cards in the town view by day (three poses) |
| Cars | yes where parked or far (whole, no doors or wheels) |
| Signals, birds | **no** (not drawn) |
| Streaming | yes (R-17's measure; not measured again) |
| Town view | 150 m and night: yes; 400 and 900 m by day: **no** (cards, the viewed house, kerb lines) |
| Overview | **no** (not built) |
| GPU budget | **no** (3.03 / 3.21 / 4.3 against 2.4 / 2.7 / 2.6); the town view's 9 ms at 783 m: yes |

Not checked: Low and High against the TS, Classic, residents on (every set is `nosims`), Firefox and Safari.
