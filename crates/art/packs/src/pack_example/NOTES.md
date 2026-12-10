# Example pack — notes

`crates/art/packs/src/pack_example` builds the two P5 example-pack models (`content/packs/example.json`) into
`web/public/assets/models/pack_example/` and their entries in `packs/pack_example/manifest.json`, an override pack
listed after the base manifest's own. Their keys are the existing `model.chefStove` and `model.whirlpoolTub`.
Built 2026-10-14; they sat in Validate › Example until checked in play (back to Kitchen and Wellness).

Each is built where the game places it (`F`, game axes; `settle!(centre = false)` and `.centre(..)` on its `Model`).
The stove's back is on the wall's face (depth −0.43; the old part's sat 2.5 cm into the wall). The tub keeps the
old part's 1.86 m square and its bench under the two bathers (seat 0.45, the default; they sit at x ±0.5 in the
middle, facing the front), with the water up to 0.65.

| Model | Moving part and clip | Played by |
|---|---|---|
| `chefStove` | the left oven door, on its bottom hinge: `oven_open` drops it 85° (1.2 s), shut again after 3 s | `practise`, the `bake` tag |
| `chefStove` | a knob and the front middle burner's flame ring (built full size, scaled to nothing): `burner_on` turns the knob 90° and grows the flame (0.5 s), for the whole use | `cook`, the `stir` tag |
| `whirlpoolTub` | the water, origin under the footwell floor, flat at rest: `fill` raises it (0.8 s), for the whole soak | `soak` |
| `whirlpoolTub` | the bubbles over the jets, origin under the floor, flat at rest: `bubbles` (a loop, `squash!` there and back, 1.6 s) swells them up through the water to the surface and back | `soak` (loop) |

`motions`: the stove `{"uses": {"cook": "burner_on", "stir": "burner_on", "practise": {"clip": "oven_open", "hold": 3},
"bake": …}}` (by the cooking step's tag too, for a meal started elsewhere; 2026-10-21: a bake no longer lights the
hob, nor a meal on the hob opens the oven); the tub
`{"uses": {"soak": "fill"}, "loops": {"soak": "bubbles"}}`. The bubbles' rise takes as long as `fill` from the same
origin, so on the first round they ride up on the rising water instead of floating over an empty tub.

**Draw calls: 4 each** (`check-glb` warns "aim for 3"), on purpose:
- the stove: its body (all plain finishes) plus the door, the knob and the flame, the plan's "knob and flame ring" —
  as the gas range and the range cooker (`crates/art/wet/src/kitchen_cooking`) do;
- the tub: its body (plain, plus the surround's `wood`) plus the water and the bubbles — the plan's extra loop (E1).
  Making the cedar surround plain satin would bring it to 3.

The old part's glass water surface, fabric towels and foliage plant are gloss, satin and satin here (no glass).
The old part's step was buried in the tub's surround; there is none.

| Model | Size (w × h × d) | Triangles | Draws | Colour parts |
|---|---|---|---|---|
| `model.chefStove` | 1.62 × 2.55 × 0.66 m | 10,416 (was 6,828) | 10,416 | Body, Handles & knobs, Tiles |
| `model.whirlpoolTub` | 1.86 × 0.93 × 1.86 m | 7,352 (was 7,104) | 7,352 | Tub, Surround, Headrests |

`check-glb`: 2 models, 0 failed; the two 4-draw warnings above. Khronos validator: 0 errors, 0 warnings each.
Clips bench at rest, open and mid-loop on WebGPU, coloured. In play (`wants-asking`, WebGPU): the stove in
the living room cooked on (door down, then shut, flame on throughout); the tub in the yard soaked in (water up,
bubbles, the resident sitting in the water). At night (`office-night`): the stove in all four facings and
the tub in the yard.

## Detail pass (2026-10-22)

Rebuilt with the forms and the kit, a helper per kind of part, so the pack people copy shows how (same keys, sizes,
parts, clips, paint and draws):
- **Stove:** the oven doors `kit::shaker!` frames round a black window with a `kit::pull!` bar; the left oven's mouth
  cut into the carcass (`kit::cut!`), so the dropped door opens onto an enamel inside with two wire racks (bent with
  `kit::fillet!` + `kit::tube!`) and a loaf on a tray; turned knobs on chrome skirts and flared burners under enamel
  caps (`revolve!`); each grate a mitred frame (`kit::moulding!`) with fingers reaching in; the hood lofted in one
  piece from its band up into the telescoped chimney, a baffle filter under it; the utensil rail bent out from the wall
  in one piece, S-hooks swept, the spatula's blade cut with slots (`extrude!` with holes), the whisk four swept loops;
  the stock pot with its rim, lid, knob and swept loop handles, the omelette `soft_box!`, pepper and salt mills turned.
- **Tub:** the acrylic shell one `loft!` (under the rim, over its flat top, rolling into the basin, down to the
  floor); the cedar cladding a slab a side extruded from an outline grooved between its boards; the foot rail a
  moulding round the base; jets with a nozzle in a chrome ring; headrests and towels stuffed; candles with dished tops;
  the plant's leaves `leaf!` blades (the family imports `plants`, as garden_decor does).

## Rebuild

```
cargo art pack_example            # the two .glb, the pack, check-glb
cargo art pack_example --preview  # tools/art/previews/pack_example/<id>.png, <id>@<clip>.png
```

## Cooking at it (2026-11-03)

The game had no place for the cook's pan on the stove, so it stood at 0.9 m in the grates at the front edge, off the
lit burner. It goes on the lit front middle burner's grate now, (0, 0) at 0.963, and the bowl the cook brought on the
cold front right one, (0.5, 0.03) (`station_spots`, `set_down_spots` in `crates/client/scene/src/characters/actions.rs`). The frying pan with the omelette on the back
right burner turned its handle out to the right along the back row: it reached across that front right burner. (No
content `surface`: a stove's hob isn't a top things are put on, as the other cookers have none.)

## The soft forms pass (2026-11-13)

No change to the build: its soft boxes take the shared form's new shape (the shared `soft_box`: rounded edges turning in equal parts, so the same triangles stand closer to the curve; puffed boxes' corners pinched in; cords following the seams). Same sizes (to 1.2 mm), parts, clips, seat and mattress heights (`cargo review sizes` and `uses` unchanged). 2 models changed shape: `chefStove`, `whirlpoolTub`; the same triangles.

## Gate to zero (2026-11-25)

Every hard edge the gate's `edges` found is eased now (stove 50 → 0, tub 9 → 0): the grates' bars and fingers are
chamfered 4 mm at their arrises, the chimney's top steps in 8 mm under the ceiling, the frying pan's lip is rolled; the
tub's rim rolls into the basin in four steps, its foot rail's corners and top arris are chamfered, and its posts take a
4 mm two-step bevel (their 6 mm one-step corners had UVs of no area: the `texels` finding). The stove's splashback,
utensil rail and hood, and the towels, candles and plant on the tub's rim, are `aside` (drawn, not the piece's own
size; no draw call more): the range measures 1.62 × 1.22 × 0.66 m and the tub 1.86 × 0.81 × 1.86 m, in their kinds
(`cargo review sizes`). Triangles 11,188 and 7,824. Both still take 4 draw calls: the stove's knob and flame each move
by their own clip, and the tub's water and bubbles each scale by their own; fewer means dropping a moving part or the
surround's wood grain (open, the owner's call).
