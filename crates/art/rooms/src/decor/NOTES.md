# Decor (`crates/art/rooms/src/decor`)

The module builds the 23 decor models into `web/public/assets/models/decor/` and their entries in
`packs/decor/manifest.json`: wall art and clocks (D1), ornaments (D2) and textiles (D3). Built 2026-10-14; they sat in Validate ›
Wall Decor, Ornaments and Textiles until checked in play.

Each is built where the game places it (`F`, game axes):
- **Wall things** (the pictures, the clocks, the shelf, the curtains) hang at their real height with their back on the
  wall face: settled with `centre = false, floor = false`, the `Model` `on_wall()` with a `centre`. `check-glb` warns
  that they float (right on a wall).
- **The hanging plant** hangs from the ceiling (2.8 m), centred, `.on_wall()`.
- **The fireplace** has a raised hearth bench (0.42 m, `HEARTH`) with the firebox above it: residents warming up
  sit on the bench's front edge, the fire behind them (content `seat`: height 0.42, forward 0.36; the fire's
  `light.height` 0.7). Since 2026-10-21 (review I-decor-01) the bench runs out to `HEARTH_FRONT` 0.45, 0.46 m in
  front of the firebox's opening (a real raised hearth's 0.4–0.5 m), so the sitter's back is 0.1 m clear of the
  opening; it ran 0.14 m out and she sat in the opening, her back in the flames. The model is 0.88 m deep, `centre`
  (0, 0.01).
- **Against the wall**, the grandfather clock and the fireplace have their backs on the wall face, and so do their
  old parts (moved forward 4 and 5 cm, 2026-10-14), and the curtains' (moved back 5 cm onto it, where the
  models' rail brackets reach). The fireplace's old part is redrawn as the model: the chimney breast round a
  dark firebox over the raised hearth bench, so a resident warming up sits on it.
- **The rest** stand centred on their tile, or lie flat (the rugs).
- **Details** (2026-10-14): the ginger jar's blue sprigs are painted-on blossom sprigs (a curving stem, three leaves,
  a five-petalled flower; `sprig`), not V-shaped pairs that read as crosses; the cat sits on its rump with a thigh
  bulging at either side and its hind feet tucked forward, not on one ball; the coat on the stand hangs by its
  collar, flaring a little to the hem, its sleeves at its sides (`coat`), not a capsule.
- **The curtains** (2026-10-21, review M-decor-02): a window's opening is its edges less 0.12 m at each end (0.76 m over
  one edge, 1.76 m over two), so each pair's rail is the opening plus its two gathered panels: 1.22 m for `curtains`,
  2.38 m for `curtainsWide` (new: window length over two edges) and `curtainsLong`. Open, the panels stack on the wall
  beside the glass, not over it; the rails run 0.1–0.2 m past the footprint, as real rails run past the frame
  (each `Model` `accept`s the gate's `footprint` check with that reason, `CURTAINS_ACCEPT`: they reach over what
  hangs next to them). The window-length pairs hang to 0.85 m, just under
  the sill (0.9), where they stopped 10 cm above it and left a strip of glass bare when drawn.
- **The bronze horse** (2026-10-21, review M-decor-01): `bronze` is a golden cast bronze (`#A47B45`, metal) that
  catches the light on its edges, its mane and tail a dark green patina (`bronze_dark`); it was a dark brown that
  read as wood beside its oak plinth.

## Detail pass (2026-10-22)

Rebuilt with the forms and the kit (`kit::moulding`, `sweep`, `loft`, `extrude`, `soft`, `jitter`): same keys,
sizes (within 2 %), centres, parts, clips, motions, paint and draws; every model under its size class's target.
- **Pictures**: each frame one mitred moulding (`kit::moulding`, new in the kit): the print's flat face with a sight
  lip, the photo's thin black section, the painting's gilt bead-cove-and-lip with carved shells at its corners and
  crest and a dark bead round the canvas, the canvas's oak L-section float frame. Mounts have bevel-cut windows. The
  art is extruded shapes: the print's curving stem and paired pointed leaves with veins; the photo's two ranges with
  snow on their ridges, haze, pines along the shore and their reflection, ripples (fewer triangles than its boxes
  had, more to see); the painting's far hills, path, fence, chimney, windows and door; the canvas wrapped round its
  stretcher (`soft!`), a torn-edged block, a brushed line and arc, small marks.
- **Clocks**: the wall clock's rolled bezel and sixty-tick minute track; shaped hands (`hand_outline`: a slim taper,
  the hour hand a spade) on both clocks. The grandfather clock: moulded plinth, waist, neck and cornice
  (`kit::moulding!`), a fielded base panel, quarter columns, a trunk door with an arched window and bead, turned brass
  hood columns, an arched pediment under urn finials, a brass dial plate with spandrels, a chapter ring with Roman
  hours (stroke by stroke, `numerals`) and a minute track, winding holes, a lens-shaped bob. Still 4 draws.
- **Wall shelf**: shelves with rounded front edges; bound books (boards, pages, spine bands, the last leaning on the
  row); a lipped pot with a pothos trailing heart leaves along the shelf (the size keeps them on it); a framed picture.
- **Ornaments**: vases thrown with feet, grooves and rolled lips; twigs and stems swept, plumes and blooms jittered,
  pointed leaves; the jar's sprigs one sweep each, a foot ring and a flanged lid with a turned knob. Pedestals
  (`pedestal`) with moulded foot and cap and a fillet framing a sunk panel on each face. The bust's head is lofted
  chin to crown (nose, lids, lips, chin, ears) under a curly cap, its chest cut at the arms with collarbones. The cat's
  tail is one sweep, legs swept, ears lofted with hollows, whisker pads, toes. The horse: a lofted barrel, swept
  neck, head, legs with knees and hocks, hooves, mane, forelock and tail.
- **Coat stand**: a turned pole with beads, legs curving to pads, brass S-hooks; the coat has a collar, lapels,
  buttons, pocket flaps, swept sleeves and cuffs; a fringed scarf over a hook; a turned hat with a band.
- **Hanging plant**: a knotted macramé hanger (strands crossing into a net under the pot, a tasselled knot), a rolled
  pot rim, jittered foliage, vines with heart leaves hanging down.
- **Fireplace**: brick lining (`brick`), fielded panels, a crown moulding, an oak shelf with a moulded nosing on scroll
  corbels, moulded jambs and lintel with corner blocks, rosettes and a keystone, three hearth slabs (top still at
  `HEARTH`), a swept grate with finials, jittered logs with pale ends (`log_end`), lofted flames; the mantel's things
  moved in front of the flue (they stood inside it, unseen).
- **Curtains**: pleats deeper at a thickened hem, easing to the heading tape; turned finials, swept brackets. Each
  panel is built drawn, its folds 15 cm apart (`FOLD`), and gathered open at rest (below, "Curtains gather").
- **Rugs**: woven motifs as stepped outlines (`diamond`): medallions, corner pieces, the round rug's leaf garland
  and star, the patterned rug's three-tier medallion and zigzag border; knotted fringes swept (the large rug's body
  is 2.75 m, its new fringe making the 2.85 m).

The pictures are flat colour shapes (matte, one draw call with the frame), not textures. Kept so (2026-10-14): a
512 px painted texture would be a draw call of its own on each picture (1 to 2) and a download, for art seen
small from the game camera, on a wall thing most houses have several of. Revisit for a close-up view.

## What moves

| Model | Clip | Kind | What |
|---|---|---|---|
| `wallClock`, `grandfatherClock` | `hour_hand`, `minute_hand` | `clock` (`at` 610) | the hands tell the game's time: each clip turns its hand once round clockwise (`spin`, 12 s), and the game holds it where the time has it (ten past ten at rest, the catalogue picture). No second hand: at normal speed a game minute is a real second |
| `grandfatherClock` | `pendulum` | `idle` | the pendulum swings ±4° about its top, a beat each 0.8 s (`rock`, 1.6 s a round), all the time near the camera (2026-10-21) |
| `grandfatherClock` | `door_open` | use `wind` | the trunk door swings open 100° on its left edge (seen from the front) as the clock is wound, and back when the use ends (`swing`, 0.8 s) |
| `hangingPlant` | `sway` | use `water`, `hold` 0.8 s | the plant, pot and hanger swing 5° out about the ceiling hook (`swing`, eased) and, played back after the hold, home: one sway (it was a `rock`, which played back swung twice) |
| `fireplace` | `flames` | use `relax` | an ember bed and tongues of flame (gloss) grow from nothing on the logs (`grow`) for the whole use; the light is the content's |
| `curtains`, `curtainsWide`, `curtainsLong` | `close` | night (held while the sim has them drawn: sim-core `curtains.rs`) | the two pleated panels, gathered open at the sides (their nodes scaled in x, about the rail end), let out to their built width until they meet (`grow` in x) |

The grandfather clock takes **5 draw calls**, the one model whose entry says so (`.draws(5)`): its body, all plain (1),
the two hands, the pendulum and the trunk door. Since 2026-10-21 (review A-decor-01) its walnut is a polished satin,
not the textured wood, which gave the draw back for the pendulum: a brass rod and bob, its origin on its top under the
hood, that swings ±4° a beat each 0.8 s, all the time near the camera (`pendulum`, `idle`, `rock`; at rest on Low),
seen through the trunk door's window. The trunk door was left shut on 2026-10-26 (review §9.2, A-decor-01) for the
fifth draw, with no use to open it; on 2026-10-31 it opens while the clock is wound (`wind`, `door_open`), the weights
behind it, and the pack entry's `draws` allows this one model the fifth (`cargo check-glb`; every other model keeps
the four). The door is a part of its own, its origin on its left edge: the hands are each held by the game's time and
the pendulum swings on its own, so none of them can carry it. The curtains'
tabs are their own fabric, so the moving panels cost one draw call each.
tabs are their own fabric, so the moving panels cost one draw call each.

| Model | Size (w × h × d) | Triangles | Draws | Colour parts |
|---|---|---|---|---|
| `model.printFramed` | 0.50 × 0.71 × 0.03 m | 1,012 | 1 | Frame |
| `model.photoPrint` | 0.75 × 0.50 × 0.03 m | 520 | 1 | Frame |
| `model.paintingClassic` | 0.84 × 0.65 × 0.05 m | 1,772 | 1 | Frame |
| `model.canvasAbstract` | 1.50 × 0.90 × 0.05 m | 1,200 | 2 | Frame |
| `model.wallClock` | 0.36 × 0.36 × 0.07 m | 2,144 | 3 | Case, Face |
| `model.wallShelf` | 0.90 × 0.66 × 0.24 m | 3,272 | 3 | Shelves |
| `model.grandfatherClock` | 0.60 × 2.12 × 0.40 m | 6,394 | 5 | Case, Face |
| `model.vaseTall` | 0.33 × 1.27 × 0.23 m | 3,318 | 2 | Body |
| `model.urnPorcelain` | 0.36 × 0.63 × 0.36 m | 3,940 | 1 | Body |
| `model.vasePedestal` | 0.40 × 1.60 × 0.40 m | 3,292 | 2 | Vase, Pedestal |
| `model.bustMarble` | 0.44 × 1.54 × 0.44 m | 3,224 | 1 | Bust, Plinth |
| `model.statueCat` | 0.31 × 0.60 × 0.41 m | 3,636 | 1 | Body |
| `model.statueHorse` | 0.47 × 1.41 × 0.44 m | 2,238 | 2 | Body |
| `model.coatRack` | 0.44 × 1.79 × 0.36 m | 5,080 | 3 | Body |
| `model.hangingPlant` | 0.46 × 1.81 × 0.47 m | 4,966 | 3 | Pot, Cord |
| `model.fireplace` | 1.96 × 2.80 × 0.88 m | 5,492 | 3 | Surround, Mantel |
| `model.curtains` | 1.30 × 1.67 × 0.10 m | 4,052 | 3 | Fabric, Rail |
| `model.curtainsWide` | 2.46 × 1.67 × 0.10 m | 6,100 | 3 | Fabric, Rail |
| `model.curtainsLong` | 2.46 × 2.58 × 0.10 m | 6,100 | 3 | Fabric, Rail |
| `model.rugRound` | 1.90 × 0.02 × 1.90 m | 3,388 | 1 | Rug |
| `model.rugLarge` | 2.85 × 0.02 × 1.85 m | 2,396 | 1 | Rug |
| `model.rugRunner` | 0.80 × 0.02 × 2.80 m | 1,808 | 1 | Rug |
| `model.rugPattern` | 2.84 × 0.02 × 1.86 m | 3,592 | 1 | Rug |

`check-glb`: 23 models, 0 failed. Khronos validator: 0 errors, 0 warnings each.

## Rebuild

```
cargo art decor            # the 23 .glb, the pack, check-glb
cargo art decor --preview  # previews/decor/<id>.png, <id>@<clip>.png
cargo art decor --check    # rebuilt and held to the committed files, byte for byte
```

## The soft forms pass (2026-11-13)

No change to the build: its soft boxes take the shared form's new shape (the soft form: rounded edges turning in equal parts, so the same triangles stand closer to the curve; puffed boxes' corners pinched in; cords following the seams). Same sizes (to 1.2 mm), parts, clips, seat and mattress heights (`cargo review sizes` and `uses` unchanged). 1 model changed shape: `canvasAbstract`; the same triangles.

## Ported to Rust (2026-11-18)

Built in Rust since 2026-11-18 (`cargo art decor`), proved against the last Blender build (`ref/blender`). The curtains' `accept`
still names this file by its old name (decor.md).

## Hard edges eased (2026-11-25)

The gate's `edges` and `texels` find none left. Every moulding's profile is eased all round (`artkit::forms::eased_loop`,
3 mm: the frames, their backs on the wall too, the painting's bead, the canvas's float frame, the pedestals' caps,
the clock's cornice, the pictures on the shelf and the mantel); the shelf boards and the mantel have their backs on
the wall eased and their ends chamfered; the surround's jambs and lintel are eased where they meet the breast; the
vases' lips, the clock's hood columns and its bob's knife edge are rolled (`artkit::forms::eased`); the bust's neck
ends inside the head. The coat on the stand is lofted through flat oval rings, where it was a lathe squashed after
its UVs were laid (its cloth stretched 2.2× at the hem and shoulders).

The grandfather clock still takes 5 draw calls (the gate's aim is 3): its body, the two hands, the pendulum and the
trunk door each move on their own, so each is a draw; with its clips kept it can't be fewer.

## Curtains gather (2026-11-25)

The curtains' `close` was their open panels scaled out 2.95× (`curtains`: 0.2 m gathered to 0.59 m drawn) and 3.9×
(`curtainsWide`, `curtainsLong`: 0.3 to 1.17 m), so drawn, the linen was stretched over 2× on 98–99 % of it and its
five folds were 23 cm wide. Each panel is now built drawn (to 1 cm past the middle) with a fold every 15 cm (4 in a
`curtains` panel, 8 in the wide ones', where there were 3 and 5), and its node is scaled in to the gathered width at
rest; `close` (`grow` in x) lets it out to as built. Drawn, the cloth is as made (0.7 % of it over 2×, the gate's
texels now measures a clip's largest key); open, it is gathered: the same width and fold depth as before, the folds
closer (3.75 cm in the wide pairs, 5 cm in the window pair, where they were 6 and 6.7) and the linen pressed together
across the folds' fronts (over 2× on 22–34 % of it, finer, never coarser, which the play camera does not show). The
tabs are built as wide as drawn tabs (stretched along the rail) and gathered with the panel to their old shape.
Triangles 3,540 → 4,052 and 4,564 → 6,100 for the extra folds; the sizes are the same.

## Wall fittings (2026-11-27)

Five wall pieces joined the set: the venetian blinds (`blinds`), the coat hooks (`coatHooks`), the doorbell
(`doorbell`), the burglar alarm's keypad (`burglarAlarm`) and the security camera (`cctvCamera`). The hooks, the bell
and the camera are still, one part each of two finishes, so 1 draw call each: the hooks' board and metal, the bell's
brass and button, the camera's housing and lens. All five are built at their real height on the wall's face
(`WALL`, −0.43 m) and declared `.on_wall()`; the blinds' two cords hang 3 cm in front of the slats, which is what sets
their 7 cm depth. The camera's bracket puts its body 0.35 m out from the wall, under the eaves.

- **Coat hooks** (looked at again 2026-11-27): each hook is a J (`kit::tube!` on a round rose), out from the board at
  1.60 m (the height `coatHooks:fetch` and its `high` reach are fitted to), dipping 1 cm and turning up 4 cm to a
  ball tip, so a coat stays on; they were straight pegs. 0.90 × 0.14 × 0.111 m, `centre` (0, −0.3745) so the board's
  back stays on the wall face; one part (`join_all`), 3,420 → 2,588 triangles, 1 draw.
- **Doorbell** (looked at again 2026-11-27): a brass bell push, an 84 mm round plate and a collar of polished brass
  (`bell_brass`, metal) round an ivory push (`bell_push`, ceramic). It was a flat tan plate that read as wood, a
  silver button and a camera's lens (a video doorbell). The button's face stays 1.34 m up and 0.394 m behind the
  middle, where the renderer's `press` reaches (client-scene `clips/reach.rs`). 0.084 × 0.084 × 0.036 m, one part, 936 → 948
  triangles, 1 draw.
- **Burglar alarm** (looked at again 2026-11-27): the armed light (`alarm_led`) glows red at night (`glow`) and
  blinks near the camera (`blink`, `idle`, 2 s a round: pushed 11 mm back into the case from 1.5 to 1.95 s, as the
  server rack's lights blink); at rest (on Low, far off) it stays lit. 2 draw calls (the case and keys, the light),
  1 more at night for the glow; it was 1 and never lit. No bell box: the content said "a keypad and a box over the
  door", but a bell box belongs high on the front outside, and stacked over the keypad inside one wall tile it would
  read as two boxes, not as an alarm; the blinking light says alarm. The description is now "A keypad by the door:
  the little light blinks all night."

The blinds shut at night (`close`, 1.2 s, `motions.night` as the curtains): sixteen 50 mm slats 45 mm apart tilt
about their own lengths from flat to 80°, where each overlaps the next by 4 mm and they make one even surface. A
part a slat would be 17 draw calls; instead they move as one (looked at again 2026-11-27: the clip swapped two parts,
the open slats thinning away while tilted ones grew down out of the head rail, which looked doubled mid-clip and
sawtoothed shut). A node's turn after its stretch along its own axes can be any linear map, and the shear that tilts
every slat about its own middle is one: turned to 45° + θ/2 and stretched √(1 + sin θ) along its depth and
√(1 − sin θ) along its height, a part built turned back 45° tilts each slat by θ, the slats' middles staying where
they are (their edges stay upright, so a slat at θ is 6·cos θ mm thick: unseen). The top slat (`slats`) carries that
turn and stretch, keyed a frame at a time; the fifteen below (`slats_below`) ride on it (`motion::attach`), their
mesh unturned and their node turned back 45°: the gate measures a part by its mesh's box, and the column built turned
measured 0.73 m deep. 2 draw calls, where it was 3 (the rails and cords; the slats, one moving part with all below
it, as the renderer and the gate both count it); 432 triangles as before. Not seen in the game yet: its moving parts
are instanced, and the old renderer's instanced normal matrix is the plain matrix, not its inverse transpose, so in the
game the slats keep their open faces' light as they tilt (the shape is right; the previews light them as they face).

`shutters` is the other window covering: two louvred panels, each a frame of two stiles and two rails round a core
with six louvres tilted 20°, the same both sides (all centred on the hinge line, 3.5 cm off the wall's face), so
folded back it shows its louvres too. By day (at rest) they lie folded back flat on the wall either side of the
window, 0.44 to 0.88 m out from its middle, past their 1 m footprint (accepted, as the curtains' rail); at night
(`close`, 1.2 s, `motions.night`) each swings 180° into the room on its hinge at the window's edge (±0.445 m) and
shuts over the glass, the two meeting at the middle. Two chrome knuckles a side stay on the wall at the hinge line.
1.765 × 0.765 × 0.05 m, 3 draw calls (the knuckles and the two panels).

`hallStand` is the whole hall in one piece: an oak board 1.7 m tall carrying a mirror in its top half, three chrome
hooks under it, and a bench with two front legs and a shoe shelf at 12 cm. The bench's top is at 0.47 m and runs
from the board (depth −0.40) to −0.08; the content's `seat` puts the hips at 0.47 m, 0.27 m behind the footprint's
middle (0.13 m off the board). A still model of three finishes.

**Wall fittings at their real height (2026-11-28).** `blinds`, `coatHooks`, `doorbell`, `burglarAlarm`, `cctvCamera`
and `shutters` ended with `settle!()`, which stood them on the floor: in the game they hung at the foot of the wall
(found in a headless play check). They now settle as the wall clock does (`settle!(centre = false, floor = false)`),
built at their heights; blinds and shutters take their measured centre (0, -0.395). The awning (outdoor) the same.
## Cat lofted (2026-11-27)

`statueCat`: the body is one loft (haunch, back, neck) instead of rump/chest/neck spheres; the chin, whisker pads,
lids and toes are gone; the front legs grow out of the chest and end in a paw sitting on the floor. Depth 0.41 ->
0.40 m.
