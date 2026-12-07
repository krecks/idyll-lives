# Fitness — notes

This module builds the five F1 home gym models into `web/public/assets/models/fitness/` and their entries in
`packs/fitness/manifest.json`: the treadmill (`model.treadmill`), the weight bench (`model.weightBench`), the
exercise bike (`model.exerciseBike`), the yoga mat (`model.yogaMat`) and the dumbbell rack (`model.dumbbells`).
Built 2026-10-14; they sat in Validate › Fitness until checked in play. Wellness at home (2026-11-19): the massage
table (`model.massageTable`), the meditation cushion (`model.meditationCushion`) and the sauna cabin for three
(`model.sauna`), each with a palette of its own (`spa.rs`, `sauna.rs`).

Each is built where the game places it (`F`, game axes; `settle!(centre = false)` and `centre` on its `Model`,
except the bike, which is centred).

## The treadmill

The belt runs along the depth, the console at the back, tilted 35° to face the runner. The runner jogs on the
belt facing the console: `characters.ts` moves them forward from the tile in front onto its middle, at the belt's
top (content `stand.height`, 0.156 m), as it does for the trampoline.

- **The slats** (`slats`): 6 strips across the belt, 30 cm apart (`SLAT`). `belt_run` moves them one slat back
  (towards the rear) in 0.13 s at an even speed (`scroll`, 2.25 m/s, a run; a clip of 4 frames: 3 failed the
  gate's even-speed test), a loop for the whole run
  (`loops: {run: belt_run}`). It was 0.4 m/s with 10 cm slats, a slow walk under a running stride (review
  A-fitness-02, 2026-10-21): the long pitch is what lets the belt run that fast and still be seen going back, as
  each frame moves the slats under half a pitch (4 cm a frame at 60 frames a second, 9 cm at the fastest game
  speed, 2.5×). The game jumps the loop home at the end of each round; the slats then stand where their neighbours
  were, and the first and last are under the motor hood and the rear roller cap (the last placed a slat short of
  the cap's far edge), so it doesn't show. `check-glb` warns that the loop ends 30 cm from where it starts: right
  for a belt.

## The exercise bike

(The bike and the yoga mat stand with their backs on the wall face, -0.43, on their `Model` `centre`; they and
their old parts reached 2 cm into the wall.)

An upright bike: stabiliser feet, a flywheel with covers at the front, the saddle 0.76 m up (content `seat`), the
handlebars and a console. **The cranks and pedals** (`pedals`) are joined round the axle; `pedals_turn` turns them
once in 1.2 s (`spin`), a loop while cycled (`loops: {cycle: pedals_turn}`). The pedals are round, so they look
the same at any angle. The rider pedals: content `"seat": {"height": 0.76, "forward": -0.12, "pedals": {"height":
0.3, "forward": 0.04, "crank": 0.16}}` puts each foot on its pedal, in time with `pedals_turn` (the right one at
the bottom at rest; `characters.ts` `pedal`).

## The yoga mat

A full 1.8 × 0.62 m mat on a 1 × 2 footprint (2026-10-21, review M-fitness-02: it unrolled to 0.9 m on one tile). At
rest it lies rolled up at the back, on the wall's face, with a foam block and a bottle. `unroll` (1 s, a
use: `uses: {yoga: unroll}`, back when the yoga ends) moves two parts together:

- **The flat mat** (`mat`), its origin under the roll's axis, built full and squeezed to 0.001 deep: it grows to the
  front (`grow`, axis Y). Flattened there, it is mostly inside the roll (`check-glb` still warns of 42 % showing:
  a 1.6 cm strip under the roll's curve, at the back on the floor).
- **The roll** (`roll`), its origin on the floor under its axis: it rolls forward with the mat's edge (`slide`)
  and shrinks onto the floor (`squash` to 0.12), leaving a curled front edge.

The mat is 1.6 cm thick: the house's floor is drawn 1 cm up, so a thinner one disappears. Rolled at rest, it
stands off the middle of its footprint (its `Model`'s `centre`, which the gate checks it is centred on) and is
shallower than it: picking follows the rolled mat as drawn, and the shadow the tiles. Yoga is a standing flow
(`characters/clips/games.ts` `yoga`), the yogi stepped onto the mat 0.4 m in front of its middle (`YOGA_AT`), facing
along it, so the dog's hands and the squat's heels stay on it.

## The weights

Lifting holds the weight (content `held`, `characters.ts` `writeHeld`): the lifter presses the bench's bar lying
down, and curls a pair of dumbbells standing at the rack. The weight is a part of its own, hidden while it's in
the hands (squashed to 0.001 in 0.2 s, `uses: {lift: …}`), and the game draws that part in the hands, so there
is never two of it.

- **Weight bench**: 2 cm forward of where the game placed it (both now stop at the wall's face), a flat padded bench
  (top 0.44 m, `PAD_TOP`, `beds.weightBench`: a bench-press bench is 0.43–0.45, so the feet reach the floor either
  side; 2026-10-21, review M-fitness-01: 0.50 m, with a leg roller at the foot where the shins would come down), a
  rack at the head end with the bar on red J-hooks (the lifter's head lies under it), and two dumbbells on the floor
  by the feet. The bar with its plates
  is `bar`, its origin at its middle (`BAR`); `bar_off` hides it (`"held": {"part": "bar", "grip": "bar"}`),
  `BAR_DELAY` (0.8 s) into the lift: the game draws the bar in the hands only once the lifter has sat down and
  lies back (0.98 s in), so it leaves the hooks then rather than vanishing for the lie-down.
- **Dumbbell rack**: two tilted shelves of two hex dumbbell pairs each on A-frames (the lower shelf's heavier),
  back on the wall's face (`RACK_SHIFT`), and a 0.7 × 0.48 m rubber mat filling the front of the tile, where the
  lifter steps in to curl (`characters.ts` `STAND_BACK` -0.6; 2026-10-21, review I-fitness-02: they stood on the tile
  in front, the mat empty between them and the rack). The upper shelf's left pair (`LIFTED`) is two parts, `dumbbell_l` and `dumbbell_r`,
  each with its origin at its middle; `pair_off` hides both (`"held": {"part": ["dumbbell_l", "dumbbell_r"],
  "grip": "pair"}`).

| Model | Size (w × h × d) | Triangles | Draws | Colour parts |
|---|---|---|---|---|
| `model.treadmill` | 0.79 × 1.44 × 1.85 m | 4,508 | 2 | Frame, Pads |
| `model.weightBench` | 0.90 × 1.20 × 1.85 m | 5,224 | 2 | Frame, Pads |
| `model.exerciseBike` | 0.53 × 1.11 × 0.90 m | 3,488 | 2 | Frame, Pads |
| `model.yogaMat` | 0.92 × 0.23 × 0.27 m (rolled) | 1,952 | 3 | Mat |
| `model.dumbbells` | 0.77 × 0.72 × 0.93 m | 3,240 | 3 | Rack, Weights |
| `model.massageTable` | 0.70 × 0.79 × 1.85 m (the table) | 5,388 | 1 | Upholstery, Frame |
| `model.meditationCushion` | 0.70 × 0.18 × 0.70 m | 1,834 | 1 | Cushion, Mat |
| `model.sauna` | 1.94 × 2.05 × 1.93 m | 7,174 | 4 | Wood, Trim |

`check-glb`: 5 models, 0 failed; warnings: the treadmill's belt loop (expected) and the yoga mat's flat strip (29 %,
was 42 %). Khronos validator: 0 errors, 0 warnings each.

## Wellness at home (2026-11-19)

- **Massage table** (2 × 2): a padded vinyl table (pad top 0.785 m, `beds.massageTable`) on oak legs with height
  knobs and stretchers, in the left tile column (x -0.5), its face cradle (a padded horseshoe on steel rods) at the
  back on the wall's face, under the lying resident's head (0.84 m behind place 0). The masseur's spot (place 1,
  [0.15, -0.25]) is clear; behind it, at the right back, an oak trolley with folded towels, oil bottles and a rolled
  towel, `aside` (`trolley_aside`): the size is the table's, the `centre` the box of both. All plain: 1 draw.
  `check-glb` warns of no mattress under place 1: the masseur stands there (the check takes every place).
- **Meditation cushion** (1 × 1): a pleated zafu (0.35 m across, a piped top seam, a covered button, a carrying loop)
  on an oat zabuton (0.7 × 0.045 m). Its top is the seat, 0.18 m (`seats.meditationCushion`): under 0.2 m, so it is
  sat on cross-legged (seats.ts `floorSit`; at 0.2 the chair's clips would take it). All `fabric`: 1 draw. The
  zabuton's tufts cost 580 triangles and did not show; it has none.
- **Sauna cabin** (2 × 2, `fillsWall`): spruce boards (plain satin: a textured finish would be a fifth draw), the back
  on the wall's face, darker posts, plinth and frames. The lower bench (top 0.45 m, `seats.sauna`) runs along the
  back with the three places on it (x -0.55, 0, 0.55; depth -0.35), the upper bench (0.9 m) behind it, its skirt the
  lower bench's backrest. The stove with its stones behind a slatted guard in the front right corner, a banded bucket
  and ladle beside it, a thermometer, a towel folded on the upper bench. The front is glass: a fixed pane and the
  glass door (`door`, hinged on its left, a spruce handle): `door_open` swings it 60° out (0.8 s, `BackOut`), `hold`
  1.5 s and `out` 1.5 s, as the soloSauna's. Glass wherever the play camera looks in at the bench: the roof glazed
  whole, one pane in a slim spruce frame (a bar over the door's post, one across over the bench's front), and each
  side wall glazed above its boards (six boards, up to 0.83 m, under the bench line; a framed pane above with an
  upright in the middle). The end seats are 0.4 m in from the side walls: behind a 2 m wall of boards the camera on
  that side hid the bather (rotations 2 and 3 in play, 2026-11-19), and under a deck of boards over the back, the
  one on the far side. The back wall stays boards (it stands on the house wall). 4 draws (plain and glass on the
  cabin, glass and the plain handle on the door), the soloSauna's count.

## Detail pass (2026-10-22)

Rebuilt with the forms and the kit, the same keys, sizes, centres, parts, clips (the treadmill's `belt_run` scroll and
its hood and cap covers as they were), motions, paint and draws; the held bar and dumbbells keep their origins.

- **Treadmill**: a rounded deck and roller cap with the roller's ends, ribbed foot treads, a lofted motor hood with a
  band and vents, transport wheels, oval uprights, handlebars bent in one piece with pulse plates and capped grips, a
  rounded console with a bezel, speakers and a safety key on its lanyard, a turned bottle in a holder.
- **Weight bench**: a piped pad, rounded beam, posts and feet with soft caps; uprights with peg holes and caps,
  J-hooks on pinned sleeves; the bar with knurling, sleeves, shoulders, turned plates with a red band, spring collars.
- **Exercise bike**: rounded stabilisers and beam, a profiled seat tube with a clamp and knob, a curved handlebar post,
  dished flywheel covers with hubs, a lofted saddle on its rail, handlebars bent in one piece, a resistance cable, a
  console with buttons; flat crank arms, pedal ends, a chainring.
- **Yoga mat**: the roll's ends show its spiral, two straps round it; the flat mat has rounded corners and alignment
  lines (`mat_edge`, a new matte colour); a soft foam block, a turned bottle with a label and a loop.
- **Dumbbells** (and the bench's two): hex heads chamfered, flats down, knurled handles, end caps; the rack's A-frames
  bent in one piece, tray shelves with lips and rubber liners, end caps, a brace; the floor mat in four tiles.

## Rebuild

```
cargo art fitness            # the eight .glb, the pack, check-glb
cargo art fitness --preview  # previews/fitness/<id>.png, <id>@<clip>.png
cargo art fitness --check    # rebuilds and fails on any byte that differs
```

## The soft forms pass (2026-11-13)

No change to the models' code: their soft boxes take the shared form's new shape (the soft box: rounded edges turning in equal parts, so the same triangles stand closer to the curve; puffed boxes' corners pinched in; cords following the seams). Same sizes (to 1.2 mm), parts, clips, seat and mattress heights (`cargo review sizes` and `uses` unchanged). 3 models changed shape: `treadmill`, `weightBench`, `yogaMat`; 11,348 to 11,300 triangles.

## Built in Rust (2026-11-18)

Built in Rust since 2026-11-18 (`cargo art fitness`), proved against the last Blender build (`ref/blender`). The yoga mat's
nodes come out `roll` before `mat` (the order they are made).

- **No hard edges (2026-11-25, gate zero).** The bike's beam, stabilisers and posts' ends chamfered and its saddle's top rolled over (two more rings), the treadmill's rails and uprights, the bench's beam and the bar's sleeves. The sauna keeps four draws (glass in the cabin and in the swinging door); the treadmill's belt loop moves its slats one on, as it should; the massage table's standing place (slot 1, the masseur) has nothing under it, as it should.

## Measured as the piece (2026-11-25)

`dumbbells`: the rubber floor mat in front of the rack is set aside (`parts::aside`, `mat_aside`): drawn as before, not the rack's size; `cargo review sizes` measures the rack 0.44 m deep (was 0.93 with the mat).

## The rowing machine (2026-11-27)

`rowingMachine` is the fan in its round cage, the footplate on its stretcher, two rails from the cage (they run into it) to
the rear foot, the seat on its carriage, the handle on its chain, and a monitor on an arm. The cage is an air
rower's: a dark drum 0.48 m across and 0.28 m wide, its axis across the machine, its back on the wall's face, with a
rim, a hub and six spokes on each face (2026-11-27: a plain white cube 0.52 × 0.60 × 0.40 m before, with a dark
square on its front). A neck up off its top holds the pivot where the chain leaves (unmoved, 0.54 m high), and an
arm up from the neck holds the monitor, 0.17 × 0.13 m, its screen facing the rower at 0.92 m, 14 cm forward of the
handle at rest, about 0.2 m clear of an adult's head at the catch by the `row` clip's 22° lean (worked out, not yet seen in the game). It is 0.56 × 0.985 × 2.15 m (0.60 m high before the monitor) in
a 1 × 3 footprint (`centre` 0, −0.355), with the seat's top at 0.33 m, 2,996 triangles (2,060 with the cube), 4 draw
calls: the still body and three moving parts, `carriage` (the seat), `chain` and `handle`. (Before 2026-11-27 it was 1.70 m long
with its seat at 0.25 m, short and low of a real rower's 2.09–2.44 m and 0.30–0.51 m in `cargo review sizes`.)

It is built from the rower's hips at the catch, 1.0 m in front of the back: the content's `seat` (0.33 m up,
`forward` −0.43, `facing` back), where the renderer puts them. The seat's middle is 4 cm behind the hips; the handle
rests 0.36 m ahead of them and 0.25 m over the seat, and the footplate, sloped 40°, lies under the soles of ankles
0.34 m ahead and 0.02 m over the seat with the toes 40° up: the resident's `row` clips (client-scene clips/rides.rs `ROWER_FEET`, `ROWER_HANDLE`) put
the palms and the feet there. (Before, the plate stood upright 0.43 m ahead, the feet ran through it, and the hands
were 11 cm past the handle: the build's numbers were taken from the seat's middle, 0.11 m behind the hips.)

`stroke` (2.7 s, a loop: `{"loops": {"row": "stroke"}, "ride": "stroke"}`) is one stroke, drive then a slower
recovery. Rest is the catch: the hips 1.0 m from the back, the handle 0.58 m high. By
0.6 s the legs have pushed the seat 0.40 m back and the handle 0.44 m along its line; by 0.9 s (the finish) the seat
is 0.45 m back and the arms have pulled the handle 0.70 m out, to 0.70 m high at the chest; by 1.25 s the hands are
away (0.48 m), by 1.5 s the body is over (0.42 m), and by 2.7 s the seat has slid back up to the catch. The handle runs
on the straight line from the pivot through its rest place (10° up), and the chain, built level from the pivot and
tilted up on its node, stretches along that line by the same keys, so its end stays on the handle. The seat part is
named `carriage` because the file keys parts by name and a ride's riders move with its clip's first part. The
resident's own `row` clip (the renderer's `RIDES`) keeps time with the loop.
