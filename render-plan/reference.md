# Reference pictures for the lit core (H-01)

What the Rust client's shading is matched to: pictures of the same lot from the TypeScript/PlayCanvas client, taken
at a pinned commit with the bench's shot tool. The lit core (`crates/client/render/src/wgsl/lit.wgsl`) follows
today's shading term for term, so a difference in a picture points at one term; the pictures below take the terms
apart so it can be found.

Status: the full set was taken from both clients and compared at H-01's P1 stage (2026-11-28/29): "The compare" at
the end has the numbers, how they were made and what still differs.

## What is shot

The village save's home lot (`?bench=village`) at **8 hours**, paused (`diag=freeze`), without the interface, at
1920 × 1080, pixel ratio 1, WebGPU, headless (a window's shots are about 2 of 255 brighter: compare like with like).

Poses (`tools/bench/render.mjs` `--poses ref`):

| Pose | Camera | For |
|---|---|---|
| `ref-8` | play camera (24 m, beta 0.86), the sun behind it | sunlit faces, shadows falling away |
| `ref-8-b` | the same lot from its other side (`at=20`) | looking into the sun: highlights, the Fresnel rise |
| `ref-8-up` | `ref-8` with the walls up | the house whole: roof, outside walls |

Per pose, one picture each:

| Name | Flags | What it isolates |
|---|---|---|
| `soft` | `diag=nosims`, `look=soft` | the whole picture, Soft |
| `classic` | `diag=nosims`, `look=classic` | the same, Classic (plain PBR) |
| `linear`, `linear-classic` | `diag=linear,nosims`, `look=soft` and `look=classic` | the lit colour before image processing: exposure, ACES, curves and vignette out of the way |
| `albedo` | `diag=albedo,nosims` | base colours: textures, vertex and instance colours, the 2.2 decode |
| `normals` | `diag=normals,nosims` | geometry and normal maps (game space, `n * 0.5 + 0.5`) |
| `sun` | `diag=linear,nosims`, `lightmix=1,0,0`, Classic | the sun alone: Lambert, the sun map, highlights |
| `sky` | `diag=linear,nosims`, `lightmix=0,1,0`, Classic | the sky's hemispheric fill alone |
| `env` | `diag=linear,nosims`, `lightmix=0,0,1`, Classic | the ambient harmonics and reflections alone |
| `flat` | `diag=linear,nosims,noshadows,noao,noclouds`, Classic | the light without the sun map, contact shading or cloud shadows |

`nosims` leaves the residents out (H-01's P1 stage is the lot without them; H-02 has its own sets). Presets: Medium
for all; Low and High for `soft` only (Low has no contact shading, no cloud shadows and FXAA).

## How

`?lightmix=` is read only on the dev server (`import.meta.env.DEV`), so every picture is taken there (the default of
`render.mjs`: it starts Vite). Before the first run: `bun run wasm`, `bun run sound`, `bun run voice:wasm` in `web/`,
and Playwright (`PLAYWRIGHT=<path to playwright/index.mjs>`, as `tools/bench/README.md` says). One tool at a time: a
second browser on the GPU changes nothing in a shot but slows both.

```sh
R=bench-results/reference            # git ignores bench-results/
P=(--poses ref --presets medium --backends webgpu --headless)   # an array: zsh does not split a plain $P
bun tools/bench/render.mjs --shots $R/soft    "${P[@]}" --diags nosims --extra look=soft
bun tools/bench/render.mjs --shots $R/classic "${P[@]}" --diags nosims --extra look=classic
bun tools/bench/render.mjs --shots $R/linear  "${P[@]}" --diags linear+nosims --extra look=soft
bun tools/bench/render.mjs --shots $R/linear-classic "${P[@]}" --diags linear+nosims --extra look=classic
bun tools/bench/render.mjs --shots $R/albedo  "${P[@]}" --diags albedo+nosims
bun tools/bench/render.mjs --shots $R/normals "${P[@]}" --diags normals+nosims
bun tools/bench/render.mjs --shots $R/sun     "${P[@]}" --diags linear+nosims --extra 'look=classic&lightmix=1,0,0'
bun tools/bench/render.mjs --shots $R/sky     "${P[@]}" --diags linear+nosims --extra 'look=classic&lightmix=0,1,0'
bun tools/bench/render.mjs --shots $R/env     "${P[@]}" --diags linear+nosims --extra 'look=classic&lightmix=0,0,1'
bun tools/bench/render.mjs --shots $R/flat    "${P[@]}" --diags linear+nosims+noshadows+noao+noclouds --extra look=classic
bun tools/bench/render.mjs --shots $R/soft-low  --poses ref --presets low  --backends webgpu --headless --diags nosims --extra look=soft
bun tools/bench/render.mjs --shots $R/soft-high --poses ref --presets high --backends webgpu --headless --diags nosims --extra look=soft
git rev-parse HEAD > $R/commit.txt
```

**The look is always named.** A bench page starts with a new player's settings, and Settings' Shading is Classic
by default: without `look=soft` every picture is Classic (the first trial's "soft" and "classic" were the same
picture, pixel for pixel). `look=` is read on the dev server and in a bench build.

(`--jobs <file.json>` takes the same lines as a list and shares one Vite and one browser.) Each folder gets
`medium-webgpu-<pose>[-<diag>].png`. A pose shot while the town is still loading comes out hazier: `render.mjs` waits
for the bench's settle, but look at the first picture of a run before keeping it.

The Rust client's side: the same lines with `--client rs` into another folder, on a bench build (`cargo
client-loader --bench`) behind the same dev server, with `cargo assets`' output served on another origin and named in
`--extra` (`opt=http://localhost:<port>/`: the dev server has only the sources, which the Rust client does not read).
It reads the same flags: `diag=` (3.2), `look=`, `lightmix=` (bench builds; `units.rs` `light_mix`, the lot scales the
hour's light as the TS does), `hour=`.

**Which TS build.** `lightmix=` needs the dev server, whose textures are the source JPEGs with mips the GPU makes
(averaged in gamma space). Players get `cargo assets`' compressed copies, whose mips are made in linear light, and so
does the Rust client: a textured floor is 1 to 2 % lighter there and differs texel by texel (the TS dev pictures
against the TS production ones: mean 0.7 to 1.1 of 255 inside the lot, 5 to 17 % of pixels over 2). The sets that
need no `lightmix` (`soft`, `classic`, `albedo`, `normals`) are therefore judged against the production build:
the same lines with `--prod --assets prod` in place of the dev server (98 s to build once, kept in
`bench-results/.dist/`).

## Comparing

```sh
cargo shots compare bench-results/reference/soft bench-results/rs/soft --out bench-results/rs/soft-diff
cargo shots sheet --out bench-results/rs/sheet --name ts --name rs bench-results/reference/soft bench-results/rs/soft
```

Order, so one difference is looked for at a time: `normals` and `albedo` first (geometry, textures and decode: these
should be exact up to edge pixels), then `sky`, `sun`, `env` (one term each), then `flat`, `linear`, then `soft` and
`classic` (the ramp and the image processing on top).

The noise floor: two headless runs of the same TS build differ in at most 0.12 % of their pixels
(`tools/bench/README.md`). **The agreed difference (set by the owner 2026-11-29)**: the lit pictures a mean difference of at most 2 of 255 and at most 5 % of pixels differing by more than 8, plus the owner's eye on the sheets. Originally proposed, per picture, from
`cargo shots compare`'s numbers: `albedo`, `normals` at most 1 % of pixels differing by more than 2 of 255 (edges:
MSAA resolve order and the cutaway's collapse differ); the lit pictures a mean difference of at most 2 of 255 and at
most 5 % of pixels differing by more than 8; and the owner's eye on the sheets, which no number replaces.

What differs by design, to be accepted on the sheet: the sky's reflection until the pre-filtered sky is bound (T-04:
until then a glossy thing out of doors reflects the ambient harmonics) and cloud shadows until R-16. "The compare"
below lists what else does.

## The compare (H-01, P1 stage, 2026-11-29)

Both clients from branch `p1/lit` (the TS client is the tree's own `web/`), Chromium 1248 headless, M3 Pro,
1920 × 1080.

**Where.** The Rust client draws the viewed lot alone (the street, the lawn's blades, hedges, fences, neighbours and
the land are P2), and from `ref-8` a neighbour's roof covers a corner of the lot in the TS picture. The numbers are
taken inside one polygon a pose, the house's footprint on screen as the TS picture shows it (pixels):

| Pose | Polygon |
|---|---|
| `ref-8` | (727,233) (1029,169) (1316,474) (1304,563) (1271,614) (1042,681) (993,692) (853,726) (798,617) (796,533) (846,522) (846,506) |
| `ref-8-b` | (648,338) (1041,260) (1372,631) (1345,760) (1310,781) (860,925) (672,488) (645,425) |
| `ref-8-up` | (718,228) (1040,171) (1319,475) (1315,565) (1271,594) (1265,619) (855,729) (840,525) (784,394) |

Windows inside the polygon show the garden and the street (4 to 7 % of it): "windows out" leaves these rectangles
(x0, y0, x1, y1) out. `ref-8`: (837,233,957,297) (1137,339,1174,421) (1196,398,1233,480); `ref-8-b`:
(716,350,766,413) (1091,350,1116,431) (1172,456,1204,544) (1235,531,1279,631); `ref-8-up`: (837,219,980,288)
(1146,337,1171,413) (1209,406,1253,488).

**How.** `cargo shots compare` takes whole pictures, so the numbers come from a scratch script (not in the tree;
numpy and Pillow), which is no more than this per pair of pictures:

```python
m = polygon_mask(pose)                      # PIL ImageDraw.polygon, the table above
d = abs(ts.astype(float) - rs)[m]           # H x W x 3, of 255
mean = d.mean(); over8 = (d.max(axis=1) > 8).mean()
```

**Against the production TS build** (what players get; inside the polygon, mean of 255 and pixels over 8):

| Set | `ref-8` | `ref-8-b` | `ref-8-up` | windows out |
|---|---|---|---|---|
| `soft` | 1.75, 4.2 % | 1.66, 3.8 % | 1.85, 3.7 % | 1.71, 3.9 % · 1.61, 3.4 % · 1.80, 3.3 % |
| `classic` | 2.21, 5.8 % | 2.00, 4.4 % | 2.10, 4.9 % | 2.15, 5.1 % · 1.94, 3.9 % · 2.01, 3.8 % |
| `albedo` | 2.41, 5.1 % | 1.84, 3.6 % | 1.09, 2.8 % | |
| `normals` | 1.75, 4.5 % | 1.77, 7.1 % | 0.61, 1.9 % | |

Pixels over 2 of 255: `soft` 16 to 20 %, `classic` 20 to 22 %, `albedo` 7 to 16 %, `normals` 6 to 18 %.

**Against the TS dev server** (every set; mean, pixels over 8; the three poses):

| Set | `ref-8` | `ref-8-b` | `ref-8-up` |
|---|---|---|---|
| `soft` | 2.32, 5.3 % | 2.34, 6.0 % | 2.63, 6.2 % |
| `classic` | 2.89, 7.3 % | 2.85, 7.3 % | 2.96, 7.2 % |
| `linear` | 2.48, 6.1 % | 2.30, 6.5 % | 2.19, 5.7 % |
| `linear-classic` | 3.01, 7.7 % | 2.72, 7.6 % | 2.68, 6.7 % |
| `albedo` | 2.85, 5.5 % | 2.49, 5.1 % | 1.56, 3.0 % |
| `normals` | 1.97, 5.1 % | 2.02, 7.8 % | 1.18, 4.4 % |
| `sun` | 1.36, 4.3 % | 1.06, 3.2 % | 1.96, 4.9 % |
| `sky` | 1.40, 3.6 % | 1.23, 3.1 % | 0.73, 1.3 % |
| `env` | 2.68, 6.1 % | 2.48, 6.6 % | 1.96, 4.8 % |
| `flat` | 3.25, 8.2 % | 3.00, 8.3 % | 2.50, 6.2 % |
| `soft`, Low | 2.37, 6.9 % | 2.22, 6.5 % | 2.57, 8.2 % |
| `soft`, High | 2.32, 5.3 % | 2.40, 6.1 % | 2.75, 6.9 % |

At twelve places on plain surfaces (walls, the fridge, the stairs' side, three floors) the finished Soft picture
without contact shading and the `linear` picture are within 0.5 of 255 of the TS's on paint and enamel and within
1 to 2.4 on the wood floors (the mips, above); `sun`, `sky` and `env` at eight such places are within 1 of 255 on
paint and enamel and within 2.2 on the wood floors.
Contact shading takes 3.0 to 4.8 of 255 off the lot's mean in the TS and 2.9 to 4.5 in the Rust client.

**Against the proposed difference** (lit pictures: mean at most 2, at most 5 % over 8; `albedo`, `normals`: at most
1 % over 2). Soft is inside it on the production textures in every pose; Classic is at it (2.0 to 2.2, 4.4 to
5.8 %; 1.9 to 2.15 and 3.8 to 5.1 % with the windows out). `albedo` and `normals` are far from 1 % over 2 and will
stay so: blended contact shadows, glass and every textured surface are in those pictures. A fair line for them is
the lit pictures'. **Set by the owner 2026-11-29: the lit pictures' line (mean ≤ 2 of 255, ≤ 5 % of pixels over 8) for every picture.**

**What still differs inside the lot** (largest first):

1. **Textures against the dev server** (above): not a fault; judge against the production build.
2. **Contact shading's shape.** The same amount over the lot (5 % less), but R-10's pass and PlayCanvas's SSAO do
   not fall alike: the Rust picture is a few of 255 lighter in patches beside chairs, on the stairs' treads and
   along some walls' feet.
3. **The glass coffee table from `ref-8`.** Today's glass writes depth and PlayCanvas sorts blended draws by
   distance: from `ref-8` the table is drawn before the contact shadows, which then fail the depth test under it
   (the floor under the glass is unshaded); from `ref-8-b` after them (shaded). The Rust client always draws
   contact shadows first: it equals `ref-8-b` and is darker under the glass from `ref-8` (13 to 15 % of that
   pose's pixels over 8).
4. **A sunlit wall the sun grazes** (the stairs' side through the window, `ref-8`): both maps shade it in stripes
   (acne), each along its own texel grid; the patch is 0.55 times as bright in the Rust `sun` picture. Today's
   bias as PlayCanvas's numbers (20, 20) leaks light through the lid and the walls' tops in the Rust map and was
   not kept.
5. **The two plates on the dining table** stand about 0.4 m from where the TS has them. Item places are the
   sim's; why the two pages differ was not followed.
6. **The sky's reflection** is still the stand-in (the ambient harmonics along the mirrored view; T-04's
   pre-filtered sky is P2): out of doors chrome and glazing are flatter. Indoors the room's picture is used, as today.
7. **Cloud shadows** are not drawn (R-16, P2). Whether one lay on the lot in the TS pictures was not checked.
8. **Edges**: the `linear`, `albedo` and `normals` views have one sample in both clients; the finished pictures
   resolve 4 samples in different orders.

Outside the polygons: everything P2 draws; a wall of the neighbour's house that stands on the plot's west edge is
drawn as the viewed house's (the planner takes every wall on the plot's rectangle; whether the TS draws it too,
under the neighbour's own box, was not checked).

Seen beside the reference set (not H-01's): with residents on, one standing at the top of the stairs is drawn by
the TS and not by the Rust client; the `close-day` pose frames a little wider in the Rust client. Neither was
followed.

## Run once (2026-11-28)

To check the recipe, not to keep: on this branch's TS client (the dev server, Chromium 1248 headless, M3 Pro), all
three poses for the first line and `ref-8` for `classic`, `linear`, `sun`, `sky`, `env`, `albedo`, `normals` and
`flat`. Each line took 23 to 32 s and wrote its pictures; `sun`, `sky` and `env` differ as they should (the sun
alone leaves everything it does not reach black but for the haze). Two faults of the first draft were found and are
fixed above: `$P` unsplit in zsh shot the default poses, and the unnamed look was Classic.

First numbers read off those pictures (regions picked by eye, so a hint, not a calibration):

- **The haze is the model's.** A wall the sun does not reach, in `sun`, is the haze alone: (25, 26, 27) of 255, in
  linear light (0.0061, 0.0066, 0.0072), which is 1.4 % of the clear colour decoded twice (0.43, 0.48, 0.50):
  `exp(-2.2 (0.0032 d)²)` leaves 98.6 % at 25 m, and the play camera is 24 m out.
- **The ground under the environment alone** (`env`: a road, base colour 0.078, and the lawn) is not the ambient
  harmonics times the base colour: it fits an AO map of about 0.75 on both plus a grey reflection of about 0.027
  before occlusion, which is 4 % of the sky along the mirrored view: the size `lit.wgsl`'s stand-in gives.
- **In Classic at 8 hours the environment outweighs the sun** on the ground (about 0.074 against 0.039 in linear
  light on the road): cast shadows are faint in `linear`, as in the stand-in lot's Classic picture.
- **The rooms get no direct sun** but through windows and doors (the house's lid casts into the sun map): in `sun`
  the whole interior is black. A caster for R-05 and R-08, not a shading term.
