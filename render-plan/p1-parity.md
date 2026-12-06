# P1 parity: the viewed lot, both clients (2026-11-29)

Milestone P1 (RUST-PLAN.md 8.1): "the viewed lot is at parity against the reference shots: house, objects, residents,
lamps, shadows, post, cutaway, picking, Build previews, mirrors". Checked on `feat/render-rs` after every P1 package
merged (13a01e4d9: H-01 + the mirror fix below), release bench build (`cargo client-loader --bench`), Chromium 1248
headless, M3 Pro, 1920 × 1080, Medium, WebGPU. Every pair below was looked at by eye, whole and cropped to the lot.

Pictures (git-ignored) in `bench-results/rs-p1/shots/`: `ts-soft`, `rs-soft`, `ts-classic`, `rs-classic` (13 poses
each), `sheet-soft`, `sheet-classic` (TS left, RS right), `ts-mirror`, `rs-mirror`, `sheet-mirror`, `build/`
(17 Build-mode scenes, `<scene>-ts.png` / `<scene>-rs.png`), `lamps/` (village-night: `ts-render/` TS, `night|close-night|garden-night.png` RS; the `ts-*.png` there are
`rs-lot.mjs --client ts`'s, which frames another, empty lot in this scene and are not comparable).

## How

```sh
# RS: dev server (web/: vite --port 5470) + cargo assets' output served with CORS on 5471
P=ref-8,ref-8-b,ref-8-up,play-day,play-day-b,play-dusk,play-night,up-day,up-night,down-day,close-day,close-night,garden-night
bun tools/bench/render.mjs --url http://127.0.0.1:5470 --client rs --shots $S/rs-soft --poses $P --presets medium --headless --extra 'look=soft&opt=http://localhost:5471/'
# TS: the production build (players' textures, reference.md "Which TS build")
bun tools/bench/render.mjs --prod --assets prod --client ts --shots $S/ts-soft --poses $P --presets medium --backends webgpu --headless --extra look=soft
# (the same with look=classic). Mirrors: mirror-scene.mjs, then TS render.mjs --scene mirror --poses mirror-day-0,mirror-night-0,mirror-day-15
#  and RS rs-lot.mjs --poses mirror-… --extra 'diag=freeze&look=soft' (render.mjs --client rs does not pass cam=mirror's scene pose).
bun tools/bench/rs-build.mjs --url http://127.0.0.1:5470 --out $S/build --size 1920x1080
```

Residents are on in every set (no `nosims`), unlike H-01's reference compare, so the numbers below are a little
worse than `reference.md`'s.

## Numbers inside the house (reference.md's polygons; mean of 255, pixels over 8)

| Pose | Soft | Classic |
|---|---|---|
| `ref-8` | 1.97, 5.2 % | 2.48, 6.9 % |
| `ref-8-b` | 2.16, 5.4 % | 2.63, 6.0 % |
| `ref-8-up` | 2.06, 4.7 % | 2.37, 5.9 % |
| `play-day` (13 h) | 2.20, 6.9 % | 2.56, 7.5 % |
| `play-day-b` | 2.20, 5.2 % | 2.59, 5.6 % |
| `up-day` | 2.41, 7.9 % | 2.37, 6.3 % |
| `play-dusk` (19 h) | 2.05, 5.3 % | 2.63, 7.0 % |
| `play-night` (21 h) | 2.00, 4.5 % | 2.38, 6.2 % |
| `up-night` | 2.37, 8.6 % | 2.85, 10.7 % |
| `down-day` | 6.90, 28.2 % | 7.49, 26.9 % (the polygon is mostly garden and street with the walls down: not the house) |

Against the proposed difference (mean ≤ 2, ≤ 5 % over 8; the owner's to set): Soft is at it (2.0 to 2.4), Classic over
it (2.4 to 2.9). The resident on the landing (TS only, below) alone is part of every `play`/`up` pose's excess.

## Per area

| Area | Matches | Differs (how) | Missing |
|---|---|---|---|
| **House** (floors, walls, finishes, windows, doors, stairs, railing, skirting, brick plinth) | Every room, finish, window, door, the stairs and railing, the plinth, from every pose; wall colours within a few of 255 | A **stray wall**: a full-height wall with windows stands alone on the plot's west edge in every RS picture (the neighbour's house's side wall on the plot's edge, drawn as the viewed house's: `reference.md` names it, the planner takes every wall on the plot's rectangle; in the TS it is part of the neighbour's whole house). In `down-day` it is a low wall | The **porch/stoop** at the back door (`play-day-b`: TS grey slab with step, RS nothing); with the walls up both clients show the ground storey roofless, alike (the neighbour's roof hides a corner in the TS). The brown **front path** patch at the door is the land's (P2) |
| **Objects** | Every thing on the lot in the same place and turn, moving parts at rest, items on tops (plates, vases, cactus), the bikes, the potted plant outside, the hutch, clock, TV, fan | The two plates on the dining table ~0.4 m off (known, H-01); RS chair seats and lamp cubes a touch lighter | none seen |
| **Residents** | The resident in the kitchen (`play-day-b`, by the fridge) drawn in both, same place and pose; residents walking out on the lawn drawn | — | The **resident on the stairs' landing** (purple top, `play-day`, `play-day-b`, `up-*`, `play-dusk`, `play-night`, every Build scene) is drawn by the TS and not by the RS (known since H-01, not followed; likely the upper storey's landing, which the RS lot does not draw residents on: not checked) |
| **Lamps** (`lamps/`: `village-night`, 21 h, 3 lamps lit; TS `ts-render/` from `render.mjs --scene village-night --poses play-night,close-night,garden-night`, RS `rs-lot.mjs --scene village-night --poses night,close-night,garden-night`) | The lamps' pools in the same places, colours and reach (the kitchen's warm floor, the dining room's), the walls' and stools' lamp shadows falling the same way (2 casting, R-09), the residents lit alike | The **lamps' own shades do not glow** in the RS: the counter and island lanterns and the dining room's lamp are bright lit cubes in the TS and dark ones in the RS (R-07's open point: glows are not wired, the templates build no glow meshes) | The street lamp and the porch light outside the lot (P2, and the porch is missing) |
| **Shadows** | Sun shadows of walls, furniture and the house on the lawn fall the same way (`ref-8`, `play-day-b`, Classic shows them best); contact shading under furniture and along wall feet in both | Contact shading's shape (R-10 against PlayCanvas's SSAO, known): RS lighter around door frames and trims (the TS's dark halo round the mirror-scene doors is absent), on the stair treads, beside chairs | Cloud shadows (R-16, P2) |
| **Post** (Soft ramp, ACES, curves, vignette, night grade) | Soft and Classic look the same as the TS's at 8, 13, 19 and 21 h; the night's blue grade and the dusk's warm fall match | RS lawn a flat brighter green (no blades, P2) which is outside the house; inside within the numbers above | Bloom: nothing to bloom without the lamps' glowing shades (Lamps) |
| **Cutaway / wall modes** | Cutaway from both sides (`play-day`, `play-day-b`), walls up (`up-day`, `up-night`), walls down (`down-day`): the same walls drop, the same wall things go with them, the same caps | The stray west wall (House) stands in all three modes | none |
| **Picking** | `rs-build.mjs`: the hover tile on the same tile, the picked thing reported (R-11's checks all ok) | — | Pointer picking is not driven by a game yet (G-10/G-11) |
| **Build previews** | All 15 shared scenes (grid, walls, door + hole, paint, paint-cover, floor, floor-cover, rooms, garage, porch, ghost, ghost-red, handles, cursor) the same films, colours, places and arrows | `invalid`: RS tints the invalid run red as `buildPreviews.ts`'s code says, the TS keeps the kinds' colours (known, R-11) | `fx`, `marker` have no TS picture to compare (R-11) |
| **Mirrors** | After the fix below: the glass in the same place, reflecting the floor planks and room from all three poses, by day and by night | RS reflection a little lighter and softer (half-size, known R-12); the TS's wall-foot SSAO round the mirror's frame is absent | — |

## Fixed here

- **No mirror in the lot since R-21 met R-12** (13a01e4d9): R-21 builds the lot's things through `contents.rs`'s
  `model` (`template_of`), which never registered a model's glass; R-12 had been built on the older path
  (`Scene::template`). The lot had 0 glasses, so `cam=mirror` found no spot and drew the default view. Now
  `Scene::add_mirrors` is shared and `model` calls it for the still body; the mirror scene reports 1 glass, 14
  reflections, and the pictures match.

## Verdict per area (P1: "at parity against the reference shots")

| Area | Met |
|---|---|
| House | **no**: the stray neighbour wall on every view; the porch missing |
| Objects | yes (plates' 0.4 m offset open) |
| Residents | **no**: the landing resident not drawn |
| Lamps | **no**: the light is at parity, the shades' glow is missing |
| Shadows | yes, within the known contact-shading shape difference |
| Post | yes (Soft at the proposed difference, Classic just over it; owner's line not set) |
| Cutaway | yes (but for the stray wall, counted under House) |
| Picking | yes (as far as a bench page drives it) |
| Build previews | yes (`invalid`'s colour is a TS question) |
| Mirrors | yes after 13a01e4d9 |
