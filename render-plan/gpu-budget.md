# GPU budget by pass (PERF-1, 2026-11-29)

Where the Rust client's GPU time goes, pass by pass, on the P1 scene (the village save's home lot alone on a flat
lawn), what was cut, and what each pass may take in P2. M3 Pro, Chromium 1248, 1920 × 1080 at pixel ratio 1,
release bench build (`cargo client-loader --bench`), `tools/bench/render.mjs --client rs`. Result files
(git-ignored): `bench-results/perf1/{before,after,toggles-day,toggles-2,shots}`.

## Read this first: what a "GPU ms" is

P1's check read 5.2 to 5.6 ms GPU on Medium for the lot alone, "as much as the whole TS village". Two things made
that number, and neither is the frame's cost:

1. **The bench drew 60 frames a second and reported 120.** `bench.ts` sets `fpsCap` to the page's `cap` (0: every
   refresh); the Rust bench set the cap only when `cap` was above 0, so a new player's 60 stayed, and `fps` counted
   frame callbacks. Every `--client rs` timing row before this package (M0, `bench-results/rs-p1`) is a 60 fps run on
   the 120 Hz display. Fixed: the cap is the page's, `fps` counts frames drawn.
2. **Apple's GPU lowers its clock under a light load**, so at vsync the time between a frame's first and last
   timestamp is not work. The same Medium orbit-day frame, the same build:

   | How it ran | GPU ms a frame |
   |---|---|
   | vsync, 60 frames drawn a second (P1's rows) | 5.55 |
   | vsync, 120 frames drawn a second | 3.9 to 4.6 (and 1.56, 2.30 in two runs of another session) |
   | no vsync, main thread: a frame alone at the full clock | 1.42 |

   The TS village, for scale: 5.0 to 5.3 ms at vsync (116 fps) and 5.0 ms without vsync (173 fps, bound by its
   4.9 ms of CPU; `nosims+nonature+notown`: 229 fps, 3.6 ms). Its GPU already runs at the full clock at vsync; the
   Rust lot's ran at about a quarter of it. **At the full clock the Rust lot takes 1.4 ms where the TS village takes
   5.0.**

So costs and budgets here are **full-clock** numbers: `--throughput` with `thread=main` (a frame runs alone, one
after the other; `gpu.frame.p50`). Runs of one session agree within 1 %, sessions within about 3 %. The vsync
numbers are kept beside them because players run at vsync, but they move by a factor of 3 with the GPU's clock and
cannot carry a budget. A row marked `overlapped` (thousands of frames a second) is not a time; `--throughput`
in the worker always is (nothing holds a worker's frame callbacks back).

**Own time.** On Apple GPUs a pass' stamp (its end minus its start) holds the fragment work of the passes before it:
`present`, one triangle, stamps 3 to 4 ms at vsync. The per-pass columns therefore give each pass' **own** time: the
passes of a frame in the order they end, each from the last end before it (or from where the passes still running
began) to its own end. Own times add up to the frame's busy time. A feature's cost is still accepted by its toggle
(`?diag=`) on the frame's time; the own column says where to look.

## The passes, full clock (ms a frame, own time; frame = GPU p50)

Before: this package's build without its cut (1 run). After: the final build (median of 2 runs). Same session
for the three presets of a column pair is not given: differences under 3 % are drift.

| preset | scenario | | frame | fps | compute | prepass | contact | main | bloom (4 kinds) | compose | present |
|---|---|---|---|---|---|---|---|---|---|---|---|
| low | orbit-day | before | 1.12 | 850 | 0.13 | – | – | 0.77 | – | 0.08 | 0.13 |
| | | after | 1.10 | 864 | 0.13 | – | – | 0.77 | – | 0.08 | 0.13 |
| low | orbit-night | before | (run failed) | | | | | | | | |
| | | after | 1.21 | 800 | 0.14 | – | – | 0.76 | 0.15 | 0.08 | 0.09 |
| low | wide | before | 1.03 | 935 | 0.15 | – | – | 0.70 | – | 0.08 | 0.09 |
| | | after | 0.96 | 989 | 0.13 | – | – | 0.66 | – | 0.08 | 0.08 |
| medium | orbit-day | before | 1.42 | 679 | 0.13 | 0.11 | 0.30 | 0.77 | – | – | 0.12 |
| | | after | 1.47 | 653 | 0.13 | 0.11 | 0.31 | 0.78 | – | – | 0.13 |
| medium | orbit-night | before | 1.63 | 598 | 0.14 | 0.11 | 0.30 | 0.76 | 0.21 | – | 0.12 |
| | | after | 1.70 | 574 | 0.15 | 0.12 | 0.31 | 0.79 | 0.22 | – | 0.13 |
| medium | wide | before | 1.27 | 757 | 0.14 | 0.11 | 0.29 | 0.63 | – | – | 0.11 |
| | | after | 1.24 | 766 | 0.15 | 0.11 | 0.29 | 0.57 | – | – | 0.12 |
| high | orbit-day | before | 1.43 | 671 | 0.13 | 0.10 | 0.29 | 0.80 | – | – | 0.12 |
| | | after | 1.42 | 672 | 0.13 | 0.10 | 0.30 | 0.77 | – | – | 0.12 |
| high | orbit-night | before | 1.62 | 594 | 0.14 | 0.11 | 0.29 | 0.76 | 0.20 | – | 0.12 |
| | | after | 1.69 | 570 | 0.15 | 0.11 | 0.30 | 0.78 | 0.22 | – | 0.13 |
| high | wide | before | 1.28 | 751 | 0.14 | 0.11 | 0.29 | 0.64 | – | – | 0.11 |
| | | after | 1.24 | 765 | 0.14 | 0.11 | 0.29 | 0.60 | – | – | 0.11 |

`sun still` and `sun movers` are under 0.005 ms a frame on average in every row (the movers' map on 26 % of
frames, 30 a second, 0.03 to 0.06 ms each at vsync; the still picture on 1 %, 2 a second, 0.2 to 0.4 ms each).
No lamp layer and no mirror pass was drawn in any measured stretch of these scenes.
The bloom at night, Medium: `bloom half` 0.09 (the resolved scene to half size), `bloom first` 0.03, eight
`bloom down` 0.05, eight `bloom up` 0.05.

**The cut changed the wide view only**: its main pass is 6 to 10 % shorter (the lawn past the sun map's edge no
longer reads the map), the frame 2 to 7 %. The orbit rows are the same within the sessions' drift (the same-session
pair is in "What was tried").

## The passes at vsync (ms a frame, own time; frame = GPU average)

Before: as P1 measured, 60 frames drawn a second (3 runs). Cap fixed: the same shaders at 120 drawn (2 runs).
After: the final build (2 runs). All move with the GPU's clock: read the table as shares, not as costs.

| preset | scenario | before (60 drawn) | cap fixed | after | after, by pass: compute · prepass · contact · main · bloom · compose · present |
|---|---|---|---|---|---|
| low | orbit-day | 4.24 | 3.87 | 3.89 | 0.26 · – · – · 2.69 · – · 0.38 · 0.53 |
| low | orbit-night | 4.86 | 3.89 | 4.33 | 0.25 · – · – · 2.72 · 0.66 · 0.36 · 0.32 |
| low | wide | 3.62 | 3.75 | 3.38 | 0.31 · – · – · 2.34 · – · 0.37 · 0.33 |
| medium | orbit-day | 5.55 | 3.93 | 4.24 | 0.21 · 0.20 · 0.69 · 2.69 · – · – · 0.42 |
| medium | orbit-night | 4.82 | 4.56 | 4.61 | 0.20 · 0.20 · 0.70 · 2.62 · 0.58 · – · 0.30 |
| medium | wide | 5.10 | 4.13 | 4.05 | 0.27 · 0.25 · 0.82 · 2.21 · – · – · 0.47 |
| high | orbit-day | 5.76 | 3.96 | 4.10 | 0.20 · 0.19 · 0.68 · 2.53 · – · – · 0.38 |
| high | orbit-night | 5.49 | 4.57 | 4.42 | 0.27 · 0.20 · 0.72 · 2.37 · 0.54 · – · 0.29 |
| high | wide | 5.28 | 3.77 | 3.90 | 0.28 · 0.22 · 0.79 · 2.08 · – · – · 0.43 |

The before run's own times by pass are in `bench-results/perf1/before/results.md` (Medium orbit-day: compute 0.37,
prepass 0.27, contact 1.06, main 3.16, present 0.55). After, at 120 frames drawn: frame p50 / p95 / p99
8.3 / 8.6 to 8.8 / 9.8 to 10.0 ms, client thread 0.65 to 0.76 ms a frame, no long task.

## What each feature costs (Medium orbit-day, full clock, one session, by toggle)

| Toggle | GPU p50 ms | fps | The feature costs |
|---|---|---|---|
| none | 1.42 | 679 | |
| `noao` (no pre-pass, no contact pass) | 1.14 | 833 | **0.28 ms**: the largest single feature (20 % of the frame) |
| `noaa` (1 sample, still `rgba16float`) | 1.33 | 714 | 0.07 to 0.09 ms for MSAA 4 and its resolve |
| `nosims` | 1.37 | 696 | 0.04 to 0.05 ms: the residents' skin pass, their draws and shading |
| `noshadows` | 1.38 | 686 | 0.02 to 0.04 ms: the sun map's reads and redraws |
| `nolayers` | 1.42 | 679 | 0: sheen and clear coat |
| `nobloom` (orbit-night: 1.62 → 1.42) | | 599 → 681 | **0.20 ms** by night, with nothing glowing in the lot yet |

The suspects P1 named, answered: contact shading is the largest feature (0.28 ms; R-10's own measure was 0.31);
MSAA 4 on `rgba16float` costs under 0.1 ms and no multisampled attachment is stored; lamp layers are not drawn again
every frame (none was drawn in 9 cells × 10 s; not measured in a scene with lit lamps, below); the skin pass with
the residents' draws is 0.05 ms; there is no overdraw to win on this GPU (the house's and the things' opaque pipelines
have no `discard`: hidden surfaces are removed per tile); by day every full-screen pass but `present` idles.

## What was tried

Build against build in one session, Medium, full clock (fps orbit-day / orbit-night / wide; main pass own ms):

| Change | fps | main | Kept |
|---|---|---|---|
| none | 679 / 596 / 761 | 0.76 / 0.76 / 0.63 | |
| The sun map not read where there is none or past its edge (`lit.wgsl` `sun_shadow`) | 689 / 599 / 784 | 0.76 / 0.76 / 0.59 | **yes**: pixel-identical |
| The sun map not read on surfaces turned from the sun | 687 / 596 / 759 | 0.77 / 0.78 / 0.63 | no: nothing won |
| The layers' lobes skipped without sheen or coat | 673 / 571 / 740 | 0.77 / 0.76 / 0.63 | no: slower |
| The ARM map read only where a row has one | 668 / – / 756 | 0.75 / – / 0.64 | no: nothing won |
| Albedo and normal maps read only where a row has them | 676 / 568 / 740 | 0.78 / 0.79 / 0.65 | no: slower |
| All five together | 661 / 581 / 762 (none then: 679 / 598 / 757) | 0.83 / 0.81 / 0.61 | no: 3 % slower in orbit |
| The scene in `rg11b10ufloat` on Medium and High (GPU p50 1.36 / 1.55 / 1.22 against 1.41 / 1.62 / 1.26) | | 0.72 / 0.74 / 0.59 | **owner's choice**, below |
| Low's maps at the preset's anisotropy (4, was 8 on every preset) | within drift | | **yes**: today's value |

**A read skipped behind a branch is not a saving on this GPU.** All five skips are pixel-identical (8 poses, Medium
and Low: at most one pixel off by 1 of 255), and a first trial said they took 2 to 12 % off the main pass. That
trial switched the skips by a uniform on every other frame inside one shader, so both sides had the branches; built
against the shader without them, four of the five are slower or equal. **Measure build against build, at the full
clock, in one session.**

**`rg11b10ufloat` on Medium and High** (today Low alone has it, as the TS): 0.04 ms less by day, 0.07 by night
(`bloom half` 0.09 → 0.04, `present` and the resolve a little), and 45 MB less in targets at 1080p (the multisampled
colour 66 → 33 MB, the resolve 16 → 8, the bloom chain half). The picture against `rgba16float`: mean 0.11 to 0.48
of 255, at most 0.08 % of pixels over 2 and 0.001 % over 16 (8 poses, `bench-results/perf1/shots/medium-rg11`
against `medium-px0`). Inside the agreed difference by itself, but the lot is already at that line against the TS
(Soft 1.7 to 2.4 mean), and 5 or 6 bits a channel can band on a dark, even wall. Not switched on: one line
(`pipelines.rs` `Key::new`, `lean`) when the owner has looked at night pictures.

## Budget for P2 (ms a frame, full clock, a frame alone; Medium orbit-day unless said)

The full town on Medium **at most 2.4 ms by day, 2.7 by night, 2.6 wide**: half the TS village's 5.0. The scene
pass keeps its pixel count (the town takes the lawn's pixels); what P2 adds is vertex work, blended layers and
more instances in the cull.

| Pass | Lot today | P2 budget | What may use it |
|---|---|---|---|
| `compute` (skin + cull) | 0.13 | 0.25 | the town's instances in the cull (five dispatches over ten views, eight of them off in most frames: a view that is off still starts its workgroups), cars, more residents |
| `sun still` + `sun movers` | under 0.01 | 0.05 on average; a still redraw at most 0.6 in its own frame | street and neighbours in the map (R-13); one heavy job a frame stays the budgeter's rule |
| `lamp layer` | 0 | 0.03 on average | Medium 2, High 4 layers, drawn on change and at the rate only |
| `mirror` | 0 | 0.10 while a glass is on screen | |
| `prepass` | 0.11 | 0.18 | street and neighbours; lawn blades, plants and the town view stay out |
| `contact` | 0.30 | 0.30 | bound by the picture's size, not the scene; off in the town view |
| `main` | 0.77 (wide 0.57) | 1.30 | land, street, grass, woods, water, sky, cars, signals, birds: every new surface measured by its toggle; a blended layer over the whole picture (water, haze, clouds) at most 0.10 each |
| `bloom` (night) | 0.22 | 0.22 | nothing: the chain's size is the picture's |
| `present` | 0.13 | 0.13 | |
| **Frame** | **1.42** (night 1.70, wide 1.24) | **2.4** (night 2.7, wide 2.6) | |

Low: at most 2.0 ms (today 1.10; no contact pass, no MSAA, `compose` 0.08 + FXAA 0.13). High: Medium's budget plus
0.1 (the sun map's 4096²).

How a package checks itself: the per-pass table of `render.mjs --client rs --throughput --warmup 12 --extra
'thread=main&opt=…'` (two runs; discard `overlapped` rows), its pass' own column against the row above and its
toggle (`--diags none,<its switch>`) on `gpu.frame.p50`. At vsync the frame must stay under the TS village's
5.3 ms too, but a vsync number alone proves nothing (the clock).

## Open

- **Contact shading, 0.28 ms**: the largest feature. R-10's compute pass was never measured against a fragment
  version (occlusion + two blurs); nothing here changes its picture, so nothing was cut.
- **The bloom's 16 small passes** (targets of 240 × 135 down to 1 × 1 and back) are 0.10 ms a night frame: one
  compute pass could do them (not on Low: `rg11b10ufloat` is no storage format), or the chain could stop at
  8 pixels if the shots allow it once lamps glow in the Rust client (R-07's open point; today nothing glows, so a
  shorter chain cannot be judged).
- **The cull runs over all ten views every frame**; in most frames eight are off and leave at once. With the
  town's instances that is the `compute` budget's risk.
- **Lamp layers with lit lamps** are not measured: the `village-night` state P1's check used is not in the tree
  (`debug-states/` is git-ignored). R-09's native measure: 0.017 ms a layer drawn.
- **Other GPUs.** Everything here is one Apple GPU. A read skipped behind a branch, a depth pre-pass the scene
  pass could test against (no hidden surface removal per tile elsewhere) and the clock's behaviour all need a
  desktop GPU to judge. Firefox and Safari not run.
- **The vsync number's swing** (1.5 to 5.5 ms for one frame) means `RUST-PLAN.md` 7's GPU targets, set at vsync
  against the TS client's full-clock numbers, should be read at the full clock too.
- `bench-results/rs-p1/compare.md`'s rs rows are 60 fps runs: its "120 fps, p99 under 10 ms" counted callbacks.
  The after table above is the 120 fps run (p99 9.8 to 10.0 ms).
