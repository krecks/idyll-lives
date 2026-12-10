# Bedroom dressing (`crates/art/rooms/src/bedroom_dressing`)

The module builds the bedroom's mirrors and dressing table (BR4) into
`web/public/assets/models/bedroom_dressing/` and their entries in `packs/bedroom_dressing/manifest.json`:
`model.mirror` (`mirror.glb`, the cheval mirror), `model.dressingTable` (`dressingTable.glb`), `model.mirrorWall`
(`mirrorWall.glb`) and `model.mirrorFloor` (`mirrorFloor.glb`). Built 2026-10-14. They sat in Validate › Dressing
until checked in play.

## Shared

- **Mirror glass (E6).** Each mirror's glass is one flat box (or oval) of a mirror material: `mirror`
  (`gloss, mirror(Mirror::Front)`) on all four (the dressing table's faces the pouf in front of it). The game lays the reflection on the glass's box, across its thinnest
  side, so **the glass stands upright**: the old parts of the cheval and standing mirrors leaned back 6° and 8°;
  these don't (a tilted pane's box would put the reflection beside it). The dressing table's glass is an oval,
  so the game draws an oval reflection; the others are rectangles.
- **Gloss, not see-through.** The mirror materials map to `gloss`, as the old parts' mirrors: Low and
  Medium reflect live in the nearest mirror, High in the nearest two, so elsewhere (the gallery, a mirror beyond those) the
  pane shows as pale gloss, never what is behind it.
- **Frames** are swept loops (`frame_loop`): a moulded cross-section (`moulding`) round a rounded rectangle or an
  ellipse, so a frame is one closed mesh. The glass is set into the frame from the front: its face is behind
  the moulding's inner lip, so the reflection (2 mm in front of the face) stays under the lip.

## The models

| Model | Size (w × h × d) | Triangles | Draws | Colour parts |
|---|---|---|---|---|
| `model.mirror` | 0.80 × 1.86 × 0.56 m | 4,312 | 2 | Frame (wood) |
| `model.dressingTable` | 0.86 × 1.53 × 0.86 m | 7,860 | 4 | Table (wood), Frame (brass) |
| `model.mirrorWall` | 0.62 × 0.96 × 0.09 m | 1,712 | 1 | Frame (black metal) |
| `model.mirrorFloor` | 0.56 × 1.78 × 0.45 m | 2,272 | 1 | Frame (brass) |

- **`mirror`** — a cheval mirror: two turned posts on feet and a low stretcher, the swing frame between them on
  brass pivots at 0.95 m, a crest with a finial. Centred on its tile (its old part was 5 cm back).
- **`dressingTable`** — its mirror against the wall, the pouf at the front (`.centre(0.0, -0.003)`; turned round
  on 2026-10-14: it stood the other way, as its old part, the stool against the wall and the player looking at
  the mirror's back). The pouf at depth +0.22, its top 0.45 m (furniture.json `seats` h 0.45, fwd 0.22, `back`:
  the sitter faces the object's back, to the mirror); the table (top 0.76 m) behind it on four tapered brass legs,
  two drawer cases either side of the kneehole, the oval mirror on a brass stand at the back edge, its wooden back
  on the wall face. On the top: two perfume bottles and a jewellery box. The build makes it as it first stood
  and turns it round at the end (`TURN_BACK`), as the old part was.
  - **The drawer.** The case on the seated resident's right (game +x: the game is left-handed) slides its drawer
    out 18 cm towards the seat in 0.8 s (`drawer_open`, `slide`), its tray hidden in the case at rest, a dark
    `inside` panel behind it. `motions` plays it for `getReady` and holds it 3 s, then shuts it.
  - **Draw calls: 4.** The still body's wood, its plain finishes (the mirror glass is `gloss`), and the drawer's
    wood and its brass knob (a wooden knob would make it 3; kept brass, as the frame). The pouf is a plain `satin`, not `fabric`.
- **`mirrorWall`** — on the wall layer: built in place at the old part's height (frame 1.0–1.9 m, ledge at
  0.97 m), its back on the wall face (depth −0.43); settled with `centre = false, floor = false` and
  its Model `on_wall()`, `centre(0.0, -0.385)`. A black metal frame, the glass, and a ledge with a cup and a
  toothbrush (as the old part: house generation hangs it over basins too).
- **`mirrorFloor`** — a full-length mirror in a slim brass frame, upright on a brass stand: two sled feet, a
  clamp up from each to the frame's bottom, a rear bar and a strut to a plate on the frame's back. Where its
  the game places it (`.centre(0.0, -0.155)`: the frame 5 cm behind the middle, the strut behind it).

### Detail (2026-10-22)

Rebuilt with the forms and the kit, same sizes, centres, glass boxes, parts, clip and draws. The frames are swept
with a moulding (`moulding`: a rounded outer edge, a cove, a bead and a lip standing in front of the glass). The glass
stays one flat piece, but gridded (`pane`; the dressing table's oval in rings, `oval`): its edges are set into the
frame, and with only its corner vertices buried there the baked shading (`artkit::shade`) greyed the whole pane; now only
its rim darkens. The cheval mirror has shaped sled feet, more turnings, an arched crest and turned brass knobs; the
dressing table turned shoes, an arched kneehole rail, faceted bottles, a piped and buttoned pouf, a tube stand with
turned finials; the wall mirror a rolled-lip tray on bent brackets with a hollow cup, a toothbrush and a tube of
toothpaste; the standing mirror sled feet turned up at the toe, clamp knobs and a strut folding at a hinge.

`check-glb`: 0 failed. Warning: the wall mirror "floats
93.6 cm above its origin" (it is on the wall, as it should be). Khronos validator: 0 errors, 0 warnings each.

## Edges eased (2026-11-25)

For the gate's `edges`: the frames' moulding (`moulding`) has its square corners eased 3 mm all round (the
back's and the lip's), the wall mirror's ledge is lofted with its corners eased and its ends chamfered 2 mm, and
the dressing table's oval ring is 36 points round (was 48), keeping it under 8,000 triangles. The dressing table
stays at 4 draw calls (its drawer's oak and brass knob, as the body's).

## In the game

Checked 2026-10-14 headless (WebGPU): the gallery next to the old parts, the clips bench
(`drawer_open`), and in play: each bought, the wall mirror on a wall, a resident sitting at the dressing table
to get ready (the drawer opens beside them and shuts after the hold), turned to other facings. With
`&quality=high` (High reflects live in the nearest two) all four reflect the room; the dressing table's oval
shows the seated resident.

## Rebuild

```
cargo art bedroom_dressing            # every .glb, the pack, check-glb
cargo art bedroom_dressing --preview  # tools/art/previews/bedroom_dressing/mirror.png, dressingTable@drawer_open.png, …
cargo art bedroom_dressing --check    # rebuilt and held to the committed files, byte for byte
```

## The soft forms pass (2026-11-13)

No change to the build: its soft boxes take the shared form's new shape (the soft form: rounded edges turning in equal parts, so the same triangles stand closer to the curve; puffed boxes' corners pinched in; cords following the seams). Same sizes (to 1.2 mm), parts, clips, seat and mattress heights (`cargo review sizes` and `uses` unchanged). 1 model changed shape: `dressingTable`; the same triangles.

## Ported to Rust (2026-11-18)

Built in Rust since 2026-11-18 (`cargo art bedroom_dressing`), proved against the last Blender build (`ref/blender`). The glass's grid is the kernel's
`subdivide_edges!` (5 cuts, grid fill), so the baked shading darkens its rim only.
