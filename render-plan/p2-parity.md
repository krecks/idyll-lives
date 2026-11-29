# P2 parity: the village, both clients (2026-11-29)

Milestone P2 (RUST-PLAN.md 8.1): "street, land, grass, woods, water, sky, cars, signals, birds, streaming, town view,
overview". Checked on `p2/parity` (af42ce678: `feat/render-rs` 37d694ed4 with this package's fixes), release bench
build (`cargo client-loader --bench`), Chromium 1248 headless, M3 Pro, 1920 × 1080, Medium, WebGPU, Soft, `nosims`.
The TS side is the production build (players' textures, `reference.md` "Which TS build"). Every pair was looked at on
its sheet (TS left, RS right).

**P2 is not at parity: 18 of 27 pictures are inside the agreed difference** (mean ≤ 2 of 255, ≤ 5 % of pixels over
8, whole picture). What keeps the other 9 out is, in every one, something no merged package draws: R-15 (woods,
flowers, impostor cards) and R-18 (cars, signals, birds, parked rides, town view, overview) did not merge, and
their modules (`client-render/src/{plants,movers,town_view,overview}.rs`) are one-line stubs.

Pictures (git-ignored) in `bench-results/p2-parity/`: `ts-soft` (27 poses), `rs6` (the final round), `sheet-rs6`,
`terms/` (the sun, sky and ambient terms alone, both clients, dev server), `gpu-5…7` (GPU time by pass).

## How

```sh
# web/: vite --port 5470; web/.assets/out (cargo assets) served with CORS on 5471
P=day-east-13,day-east-16,day-north-13,play-day-b,play-day,play-dusk,play-night,ref-8-b,ref-8,ref-8-up,sky-day,sky-dusk,sky-night,street-day,street-night,town-centre-400-day,town-centre-900-day,town-home-150-day,town-home-400-day,town-home-400-night,up-day,up-night,water-day,water-dusk,water-low,wide-day-0,wide-night-45
bun tools/bench/render.mjs --url http://localhost:5470 --client rs --shots $S/rs6 --scene village --poses $P --presets medium --headless --diags nosims --extra 'look=soft&opt=http://localhost:5471/'
bun tools/bench/render.mjs --prod --assets prod --client ts --shots $S/ts-soft --scene village --poses $P --presets medium --backends webgpu --headless --diags nosims --extra look=soft
cargo shots sheet --out $S/sheet-rs6 --name ts --name rs $S/ts-soft $S/rs6
```

`--scene village` matters: without it the `town-*` poses ask for the `town-day`/`town-night` scenes, which are not
in the tree, and the page never gets ready (246 s a pose). `cargo shots compare` counts pixels over 2 and 16; the
agreed line's "over 8" was counted with a short script (the largest channel difference a pixel).

## Numbers (whole picture; mean of 255, pixels over 8)

| Pose | Before this run (e79534b25) | Now | Inside |
|---|---|---|---|
| `ref-8` | 2.35, 3.5 % | 1.29, 3.3 % | yes |
| `ref-8-b` | 1.90, 2.6 % | 1.15, 2.5 % | yes |
| `ref-8-up` | 2.34, 3.5 % | 1.28, 3.3 % | yes |
| `play-day` | 2.68, 5.4 % | 1.70, 4.7 % | yes |
| `play-day-b` | 1.82, 2.2 % | 1.39, 2.1 % | yes |
| `play-dusk` | 2.03, 2.2 % | 1.04, 2.1 % | yes |
| `play-night` | 1.06, 1.8 % | 0.89, 1.8 % | yes |
| `up-day` | 2.67, 5.4 % | 1.69, 4.7 % | yes |
| `up-night` | 1.10, 1.9 % | 0.93, 1.8 % | yes |
| `day-east-13` | 3.64, 7.1 % | 2.57, 5.5 % | **no** |
| `day-east-16` | 3.31, 2.9 % | 1.68, 2.3 % | yes |
| `day-north-13` | 6.26, 13.5 % | 1.15, 2.2 % | yes |
| `sky-day` | 3.31, 7.7 % | 2.06, 6.1 % | **no** |
| `sky-dusk` | 2.41, 4.3 % | 1.37, 2.8 % | yes |
| `sky-night` | 1.37, 2.8 % | 1.12, 2.2 % | yes |
| `street-day` | 1.73, 2.3 % | 1.19, 2.1 % | yes |
| `street-night` | 1.08, 1.9 % | 1.17, 1.8 % | yes |
| `wide-day-0` | 2.04, 3.7 % | 0.89, 1.8 % | yes |
| `wide-night-45` | 0.89, 1.6 % | 0.59, 0.7 % | yes |
| `water-day` | 3.92, 11.4 % | 2.99, 11.0 % | **no** |
| `water-dusk` | 2.73, 9.9 % | 1.62, 9.4 % | **no** |
| `water-low` | 3.50, 6.1 % | 3.31, 6.1 % | **no** |
| `town-home-150-day` | 1.97, 6.1 % | 1.40, 4.9 % | yes |
| `town-home-400-day` | 6.28, 19.7 % | 4.83, 18.5 % | **no** |
| `town-home-400-night` | 1.83, 8.9 % | 1.58, 8.3 % | **no** |
| `town-centre-400-day` | 5.38, 15.8 % | 3.89, 14.6 % | **no** |
| `town-centre-900-day` | 6.33, 20.2 % | 4.99, 20.0 % | **no** |

`feat/render-rs` itself (37d694ed4) draws black on Medium and High (below): its numbers are 27 to 103.

## Per area

| Area | Matches | Differs (how) | Missing |
|---|---|---|---|
| **Street** (neighbours' houses, roofs, porches, roads, sidewalks, paths, fences, hedges, lamp posts, mailboxes, lot trees) | Every house, road, sidewalk, fence, hedge and prop where the TS has it, from every pose; by night the lit windows, lamp glass and pools (`street-night` 1.17, `wide-night-45` 0.59) | Roofs seen close and face on (`day-east-13`): the TS's shingles show more relief (fine-detail contrast 10.6 against 8.4 of 255), the RS roof a little paler; not found (same maps, sizes, anisotropy 8) | `set_up` has no caller: every neighbour's home glows at night, the TS's only where someone is up (R-17's open point; in `nosims` shots both light all) |
| **Land** (tiles, town ground map, farmland, pads) | Relief, fields, sand round the water, paths and pads | In the town view the woods' floor shows as dark green patches the TS covers with trees | — |
| **Grass** | The lawn's tone and blades (inside the line on every lot pose) | Lawn 0 to 1 of 255 off after the reflection fix (was 1 to 3 lighter) | **Flowers in the lawn** (daisies, the coloured dots of `play-day`, `sky-day`): R-15 |
| **Woods** | The trees that are things on lots (the street's models), now with their turn and size | — | **Every tree, bush row and hay bale of the landscape** (`water-*`: the tree line, the shrubs along the field; the hill's trees behind the houses in `sky-day`), **the town view's woods** (`town-*-400/900`: the largest difference of the set, 15 to 20 % of pixels) and impostor cards: R-15, and T-04's impostor bake was not written |
| **Water** | The lake's shape, colour, ripples and shore by day and at dusk | — | Nothing of its own: `water-*` are out by the trees round it alone |
| **Sky** | Dome, haze, clouds' band at 13, 19 and 21 h (`sky-dusk` 1.37, `sky-night` 1.12) | — | — |
| **Cars** | — | — | **Parked cars** (`play-day`, `day-east-13`, `sky-day`: the estate car on the drive), driving cars, car doors, garages' cars: R-18. S-08's `client-scene/src/cars.rs` is not drawn by anything |
| **Signals** | — | — | Signal heads at junctions: R-18 (not in any pose of this set; not checked) |
| **Birds** | — | — | Garden birds: R-18 (S-09's `birds.rs` not drawn; none in a `nosims` shot, not checked) |
| **Parked rides** | Bikes that are things on the viewed lot | — | Residents' rides parked on other lots (`day-east-13`: the blue one by the wall): R-18 |
| **Streaming** | The street streams round the camera (R-17: roam bench without a frame over 33 ms); the bench's settle now waits for it and for the windows | — | Not measured again here |
| **Town view** (`cam=over`, 150 to 900 m) | The same town street for street, buildings, fields, ponds, lamps and windows by night; `town-home-150-day` inside the line | Drawn as the play view from far: no small-prop hiding, no `setTownView`, lots' own detail kept | The town view's own form, woods, tags, ghosts, highlights: R-18, R-15 |
| **Overview** | — | — | The overview and its use overlay: R-18. `cam=town` (the menus' town) not shot |

## Fixed here (this run and the one before it on this branch)

- **Medium and High drew black** on `feat/render-rs` since the scene went to `rg11b10ufloat` on every preset: the
  cut-out rows (`leaves`, `object_cutout`, `resident_shell`) asked for alpha-to-coverage, which WebGPU refuses on a
  target without alpha, so every command buffer was invalid (native wgpu does not check; R-14's notes name it).
  Now a cut-out's shader writes its cover as the sample mask (`surface.wgsl`, `resident.wgsl` `Cut`), the
  pipelines never ask for alpha-to-coverage: the owner's format stays, and the picture is the `rgba16float` one
  within 0.4 of 255 mean (0.0 to 0.2 % of pixels over 8). **This fix is needed on `feat/render-rs` whatever
  becomes of the rest.**
- **Reflections out of doors 1 to 3.5 of 255 too light** on roofs, roads, sidewalks and the lawn (every day
  picture: the whole-picture mean fell by about 1). PlayCanvas's `occludeSpecular` multiplies `dReflection`
  whole, a `vec4` whose alpha is the reflection's weight, so the AO map takes the reflection twice, and the look
  gives the contact shading back to the colour alone, so the contact stays once. `lit.wgsl` `light_pbr` does the
  same now. Found term by term (`terms/`: sun, sky fill and ambient alone on both clients; the ambient term was
  4 to 5 of 255 lighter on up-facing surfaces by the materials' AO means: roof 0.76, road 0.73, siding 0.97).
- **Trees and garden plants had no turn or size of their own**: the trees pack overrides `model.tree*` without
  `vary`, and the lot view's manifest read dropped the overridden entry's (`registry.ts` `extended` keeps it).
  `day-north-13` 6.26 → 1.15.
- **Night shots taken within a second of a day pose had the day's window panes** (all lit, or the last hour's):
  the street lights its panes at most once a second, and the bench's settle did not wait for it.
- From the run before (commits 3b966327f to e79534b25): the bench's street, over and zoom cameras; a batch hidden
  when its bundle was recorded is drawn once shown (street lamps' pools after a day, groups streamed in); the land
  drawn with the opaque things and after them; the viewed lot's fences and hedges; the sky's reach in the town
  view; the street lamps' glass a face at a time; settle waits for the street.

## GPU budget (`gpu-budget.md`): not met

Medium, full clock (`--throughput`, `thread=main`, median of 2 runs; machine load 4 to 9 from other agents' builds):

| scenario | budget | before this run | now | compute | prepass | contact | main | present |
|---|---|---|---|---|---|---|---|---|
| orbit-day | 2.4 | 3.52 | **2.92** | 0.26 | 0.31 | 0.33 | 1.86 | 0.11 |
| orbit-night | 2.7 | 3.70 | **3.13** | 0.28 | 0.32 | 0.33 | 1.86 | 0.11 (bloom 0.17) |
| wide | 2.6 | 4.59 | **4.04** | 0.30 | 0.63 | 0.32 | 2.63 | 0.11 |

Over by 0.5 ms in the play view and 1.4 ms wide; under the TS village's 5.0 in all three. Pass budgets: `compute`
0.26 to 0.30 against 0.25, `prepass` 0.31 to 0.63 against 0.18, `main` 1.86 to 2.63 against 1.30. At vsync (120
frames drawn a second): 4.4 to 5.0 ms average on Low, Medium and High, under the TS's 5.3 (a clock-bound number).

What each part costs (by toggle or by leaving it out, one session each):

| Part | orbit-day | wide |
|---|---|---|
| The street, whole (`street=0`), before the cut | 1.06 | 2.43 |
| — its models' copies (trees, hedges, bikes, mailboxes, lamps) | 0.08 | **0.72** |
| — props and fences | 0.15 | 0.33 |
| — ground layers and sidewalks | 0.13 | 0.30 |
| — house silhouettes | 0.05 | 0.20 |
| The lawn's blades (`nograss`) | 0.41 | 0.05 |
| The land against the flat stand-in (`standin=1`) | 0.37 | 0.45 |
| Water, clouds (`nowater`, `noclouds`) | 0 | 0 |

Cut here: a street group's big meshes are one mesh a 32 m square instead of one a 128 m group (`street.rs`
`split`): the cull leaves out what is not in view. −0.5 ms in both views (prepass 0.58 → 0.31, main 2.19 → 1.86 in
the play view), 1,556 → 2,806 draws, client thread 2.3 → 1.8 ms a frame, the picture the same pixel for pixel.

What is left, by size: the wide view's model copies (0.72: every tree, hedge and bike within 100 m of the target
at full detail; far versions exist for few models), the blades (0.41, R-14's open point), the land's discard
(0.37, R-13's lever), the street in the pre-pass. None is a one-line cut; R-15's impostors and cluster pulling for
the street's models are the plan's answers. The missing woods, flowers and cars will add to these numbers.

## Verdict per area (P2: at parity against the agreed difference)

| Area | Met |
|---|---|
| Street | yes (roof relief close up open; who is up not wired) |
| Land | yes |
| Grass | yes for the lawn; **no** for flowers (R-15) |
| Woods | **no** (R-15, T-04's impostor bake) |
| Water | yes (its poses are out by the trees round it) |
| Sky | yes |
| Cars, signals, birds, parked rides | **no** (R-18) |
| Streaming | yes (R-17's measure; not measured again) |
| Town view | **no** (R-18; drawn as the play view from far, without woods) |
| Overview | **no** (R-18) |
| GPU budget | **no** (2.92 / 3.13 / 4.04 against 2.4 / 2.7 / 2.6) |

Not checked: Low and High against the TS (both draw: High is Medium within 0.4 of 255; Low was not compared),
Classic, residents on (every set is `nosims`), `cam=town`, Firefox and Safari.
