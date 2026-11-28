# Reference pictures for the lit core (H-01)

What the Rust client's shading is matched to: pictures of the same lot from the TypeScript/PlayCanvas client, taken
at a pinned commit with the bench's shot tool. The lit core (`crates/client/render/src/wgsl/lit.wgsl`) follows
today's shading term for term, so a difference in a picture points at one term; the pictures below take the terms
apart so it can be found.

Status: the recipe is written and was run once (the numbers at the end). H-01's P1 stage takes the full set and
compares; nothing is compared yet, because the Rust client does not draw the lot (R-05).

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

The Rust client's side, once `render.mjs --client rs` shoots (T-01, after R-05): the same lines with `--client rs`
into `bench-results/rs/<name>`. The Rust client reads the same flags: `diag=` (3.2), `look=`, `lightmix=`
(`units.rs` `light_mix`; the app passes it to `FrameBlock::set_light`), `hour=`.

## Comparing

```sh
cargo shots compare bench-results/reference/soft bench-results/rs/soft --out bench-results/rs/soft-diff
cargo shots sheet --out bench-results/rs/sheet --name ts --name rs bench-results/reference/soft bench-results/rs/soft
```

Order, so one difference is looked for at a time: `normals` and `albedo` first (geometry, textures and decode: these
should be exact up to edge pixels), then `sky`, `sun`, `env` (one term each), then `flat`, `linear`, then `soft` and
`classic` (the ramp and the image processing on top).

The noise floor: two headless runs of the same TS build differ in at most 0.12 % of their pixels
(`tools/bench/README.md`). **The agreed difference is the owner's to set at the P1 stage**; proposed, per picture, from
`cargo shots compare`'s numbers: `albedo`, `normals` at most 1 % of pixels differing by more than 2 of 255 (edges:
MSAA resolve order and the cutaway's collapse differ); the lit pictures a mean difference of at most 2 of 255 and at
most 5 % of pixels differing by more than 8; and the owner's eye on the sheets, which no number replaces.

What will differ by design, to be left out of a compare or accepted on the sheet: the sky's reflection until the
pre-filtered sky is bound (T-04, R-04: until then a glossy thing reflects the ambient harmonics), cloud shadows
until R-16 (`noclouds` on both sides meanwhile), contact shading until R-10 (`noao` on both sides meanwhile).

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
