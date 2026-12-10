# Lazy pack — notes

`crates/art/packs/src/pack_lazy` builds the six P10 lazy models into `web/public/assets/models/pack_lazy/` and their entries in
`packs/pack_lazy/manifest.json`, an override pack listed in the base manifest. Built 2026-10-14; they sat in
Validate › Lazy until checked in play.

Each is built where the game places it (`F`, game axes; `settle!(centre = false)` and `.centre(..)` on its `Model`).
What the renderer fixes is kept: the bed's mattress top at 0.49 (`furniture.json` `defaultBed` 0.5; it is in `blanket_beds()`, `crates/client/scene/src/characters/seats.rs`, so no
duvet is modelled, only a throw folded at the foot), the pod's and the poufs' seats at 0.45, the vibration plate's
deck at 0.125 (content `stand.height` 0.12, where the resident stands).

| Model | Moving part and clip | Played by |
|---|---|---|
| `snoozecloudBed` | the head section of the mattress and its pillows, hinged on its front edge: `head_up` raises it 30° (1.2 s), `hold` 2 s | `sleepIn` |
| `napPod` | the hood, a band of a sphere about the egg's upper half, folded back over its top: `hood` swings it 60° forward, half over the opening (1 s). The egg is 1.54 m tall and the hood turns about a point 1.05 m up with a 0.5 m radius, clear of a grown-up's crown (about 1.4 m) when it is over (2026-10-21: an egg of 1.42 m, the hood about 0.95 m with a 0.48 m radius, closing onto the head); the seat's middle at depth 0.1 (`furniture.json` fwd 0.05, front 0.42) | `powerNap`, `curlUp` |
| `quiltTable` | the quilt's back edge, hung from the table top: `quilt` lifts it 70° over the sitters' laps (0.8 s). A 0.5 m deep top (from −0.03 to 0.47) with the quilt draped hollow over its front and ends to the floor, so the legs go in under it from the back and the feet stay inside; the poufs at depth −0.2, the hips there (`furniture.json` `lazy.quiltTable` fwd −0.2). 2026-10-21: a solid quilt block 0.4 deep and the hips at the footprint's middle, the shins and feet out of its front | `tuckIn`, `doze` |
| `deliveryLocker` | the left locker of the middle row, hinged on its outer edge: `door_open` swings it 105° open on a takeout bag (0.7 s), `hold` 2 s | `takeout`, `noodles` |
| `vibePlate` | the deck the resident stands on: `shake` rocks it ±3° side to side, four times a second (0.25 s, a loop). The column stands at the plate's far end, which the stander faces, its handlebar at 1.1 m with arms reaching back to grips either side of them (2026-10-21: a short bar at the hip 30 cm ahead) | `shake` (loop) |
| `smartHub` | the tablet, hinged in its dock: `screen_up` tilts it from lying back (72°) up to 15° (0.8 s) | `program`, `story` |

Where the plan's table says "Loop (E1) … Until then static" (the plate), the loop itself is built.

**Deviations.**
- `head_up` has `hold` 2 s (the plan names none). Sleepers lie with their heads at the back of the bed (0.84 m behind
  its middle), on the head section: held up for the whole nap it covers their heads. Raised for 2 s it shows as they
  lie down and settles flat for the nap. The two accent cushions stand at the bed's outer corners, clear of the heads.
- `shake` is 0.25 s long, not about 1 s: one slow rock a second reads as tilting, not vibrating.
- The nap pod keeps inside its 1x1 footprint (0.88 × 0.91 m), its hood's back on the wall face (centred on its
  `Model` `centre`; its rug 3 cm further in than first built, so it stays on the tile). The egg is 1.42 m tall with
  its hood, so a sitter's head (about 1.3 m) is inside it. Its old part drew the egg, the hood folded back on
  top and the rug as the model has them (it overhung the tile at 1.15 m deep, and stood 3 cm into the wall).
- The quilt table stands on the wall face too (`centre`), as its old part stood.
- Colour parts: the plan's "Body, Upholstery" fit the bed, the pod and the quilt table. The locker, the plate and the
  hub have no upholstery: they offer Body with Doors and Trim, Trim and Deck, and Speaker.

**Draw calls: 3 or fewer.**
- the bed: base, headboard and feet plain, the mattress foot and throw `fabric`; the head section all `fabric` (the
  pillows too);
- the pod: the egg, stem and base plain, the seat, back cushion and rug `fabric`; the hood `fabric`;
- the quilt table: the top plain satin (`oak`), the quilt, poufs and cushions `fabric`; the flap `fabric`;
- the locker (2): all plain, the door plain;
- the plate (2): all plain, the deck plain;
- the hub: the table `wood`, the speaker plain satin, the tablet plain.

| Model | Size (w × h × d) | Triangles | Draws | Colour parts |
|---|---|---|---|---|
| `model.lazy.snoozecloudBed` | 1.86 × 1.29 × 1.86 m | 8,060 | 3 | Body, Upholstery (the mattress), Throw |
| `model.lazy.napPod` | 0.92 × 1.54 × 0.91 m | 6,970 | 3 | Body (the egg), Upholstery (the cushions), Hood |
| `model.lazy.quiltTable` | 1.82 × 0.77 × 0.93 m | 8,408 | 3 | Body (the table top), Upholstery (the quilt), Poufs |
| `model.lazy.deliveryLocker` | 0.86 × 1.96 × 0.81 m | 5,256 | 2 | Body, Doors, Trim |
| `model.lazy.vibePlate` | 0.67 × 1.25 × 0.77 m | 2,862 | 2 | Body, Trim, Deck |
| `model.lazy.smartHub` | 0.60 × 0.81 × 0.84 m | 2,282 | 3 | Body (the table), Speaker |

`check-glb`: 6 models, 0 failed; one warning (the pod's depth, above). Khronos validator: 0 errors, 0 warnings
each. Clips bench: every clip at rest and open on WebGPU (the bed from the side, the quilt from behind).
In play (`wants-asking`, WebGPU): each object used by a resident: the bed's head rising as they lie down for a lie-in
and settling, the pod's hood over a power nap, sitting tucked in at the quilt table (the flap's lift seen on the clips bench; in play the poufs hide it), the locker door open for a takeout,
shaking on the plate, programming on the hub; the quilt table turned to all four facings in the yard, the others to
one or two; colours on the clips bench; at night (`office-night`) in the house.

## Detail pass (2026-10-22)

Rebuilt with the forms and the kit, keeping every key, size, centre, part, hinge, clip, `motions` and `paint`
(triangles before → after: bed 4,772 → 7,904, pod 4,308 → 6,702, quilt table 3,696 → 7,608, locker 3,104 → 5,256,
plate 1,452 → 2,862, hub 2,236 → 2,282; draws unchanged).

- `snoozecloudBed`: a piped soft base on turned birch feet; the headboard two clouds cut from outlines (the upper
  envelope of their bumps) and bevelled round; a quilted soft mattress foot with piping, a folded throw with its
  rolled fold (the old throw's drop hung inside the mattress), a remote with buttons. The head section: a piped soft
  mattress, plump pillows, accent cushions.
- `napPod`: the egg's lip rounded, more segments; a turned stem and base; a lofted, piped seat (top 0.45), buttons on
  the back cushion, a soft pillow, a jittered shag rug. The hood: finer, piped along its front edge, its channels'
  seams swept across it.
- `quiltTable`: the quilt puffed over the top and stitched in rows, hanging down the front and ends in soft folds
  (swept along a wavy path) to a band at its hem; a turned bowl of mandarins with a leaf, mugs with handles, a plate
  of biscuits; soft poufs with piped tops, soft back cushions. The flap: soft, banded at its hem and top.
- `deliveryLocker`: each door with a vent of slots (an outline with holes), a recessed pull, a status light and a
  number plate; a keypad of keys, a camera, a logo; a taped parcel with its label, a soft takeout bag with its top
  folded and handles.
- `vibePlate`: a soft base with a lime band swept round it and feet; an oval column curving up to the console, the
  handlebar bent from one tube (`kit::fillet!`) with rounded grips; the console with a screen and buttons; a lofted
  bottle. The deck: a ribbed pad with two footprints (outlines).
- `smartHub`: splayed tapered legs, a lofted speaker with buttons by its ring, a dock with its slot, books with
  pages, a turned robot vacuum with a bumper band, turret, wheels and side brush. The tablet: an app grid, a dock bar
  and a camera.

`check-glb`: 6 models, 0 failed, no warnings (the pod's depth warning is gone). Khronos validator: 0 errors,
0 warnings each.

## Rebuild

```
cargo art pack_lazy            # the six .glb, the pack, check-glb
cargo art pack_lazy --preview  # tools/art/previews/pack_lazy/<id>.png, <id>@<clip>.png
```

## The soft forms pass (2026-11-13)

The snoozecloud bed's mattress halves and pillows are `resting`, the nap pod's pillow sewn flat and stuffed (`waist`). Besides, its soft boxes take the shared form's new shape (the shared `soft_box`: rounded edges turning in equal parts, so the same triangles stand closer to the curve; puffed boxes' corners pinched in; cords following the seams). Same sizes (to 1.2 mm), parts, clips, seat and mattress heights (`cargo review sizes` and `uses` unchanged). 5 models changed shape: `deliveryLocker`, `napPod`, `quiltTable`, `snoozecloudBed`, `vibePlate`; 30,332 to 31,556 triangles.

## Gate to zero (2026-11-25)

Every hard edge the play camera showed is eased (14 to 0): the pod's lip a half round, its stem eased, the quilt's
drapes' ends eased, the bowl's and plate's rims rounded, the plate's column ends and collar eased. The quilt table
pays with plainer mandarins, mugs and poufs (7,972 triangles), the bed with plainer feet under its base (7,900).
The locker's doorstep order and the hub's robot are drawn `aside`. The quilt table stays a `lowTable` it doesn't
match (its poufs at 0.45, its top at 0.635): no kind in docs/review/reference.json is a raised kotatsu.

## Audit (2026-11-25)

`napPod`: its bevels take their angles from the kernel's Blender arc sine (artkit `bevel`; a hair of shape at most,
towards Blender's build).

The quilt table's poufs (where residents sit), their back cushions and the bowl, mugs and biscuits on its top are
`aside` (`set`): it measures 1.82 × 0.67 × 0.56 m, the table under its quilt, its top at chair height (0.63 m), a
high kotatsu sat at from poufs. No draw call more (2026-11-25).
