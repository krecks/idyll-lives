# X-01: the final benchmark, TS (old) against RS (new)

Taken 2026-12-04 15:01–18:35 on `feat/render-rs` f840b1d4e (all fix rounds through U-13), T-06's way (`parity.md`
section 1; T-06's scripts reused: `bench-results/final/run.sh`, `rerun.sh`, `vs-table.py`, raw output beside them,
git-ignored). M3 Pro, Chromium headless on the real GPU, 1920×1080, DPR 1, 120 Hz vsync unless "throughput". The M1
was unreachable: both builds were made here. No other agent ran; 1-min load before each step 2.0–6.0 (`run.log`).

Builds: TS = the production bench build (`--prod --assets prod`), the P4c build 3870dbb09b546627a7d4 reused (since
T-06 the TS sources changed only in a bench comment, the `mirror-still` speed flag and the land hook's `dt`: no game
path); TS dev server for `steps.mjs` and the edit session; `gameplay.mjs --prod` made its own build of this tree
(source assets), as at T-06. RS = the release bench build (`cargo client-loader --bench`, left in `web/.rs`); sizes on
a plain release build (`cargo client-loader`, then `tools/ci-wasm-size.sh`). Medians of 3 rounds, (min–max) where the
rounds differ.

## The table

| Measure | TS (old) | RS worker (new) | RS main (new) | T-06 RS worker / main (drift) | Target | Met? |
|---|---|---|---|---|---|---|
| Medium orbit day: frame p50 / p95 / p99 (vsync) | 8.3 / 9.1 / 16.7 | 8.3 / 9.3 / 9.3 | 8.3 / 9.0 / 9.3 | 8.3 / 9.3 / 9.3; 8.3 / 9.0 / 9.3 | 8.3 / ≤ 8.8 / ≤ 10, no missed refresh | no missed refresh: yes; p95 is rAF jitter, as at T-06 |
| Medium orbit day: CPU a frame | 4.26 (3.98–4.26) | 1.46 (1.40–1.48) | 1.50 (1.44–2.33) | 1.40; 1.38 | ≤ 1.5 | yes (main's 2.33 is the 60 Hz round) |
| Medium orbit day: CPU p99 / GPU p99 | 7.09 / 7.16 | 3.77 (2.75–4.91) / 6.82 | 4.65 (2.56–12.35) / 5.95 | 5.40 / 6.19; 2.06 / 6.05 | ≤ 3 / ≤ 7 | GPU yes; CPU p99 no (worker better than T-06, main worse) |
| Medium orbit day: GPU avg / p95 (vsync) | 5.06 / 6.30 | 4.81 (4.26–5.14) / 6.54 | 4.29 (4.25–7.71) / 5.51 | 4.39 / 5.68; 4.23 / 5.60 | ≤ 4.2 / ≤ 5.5 | no, by 0.01–0.6 (vsync clocks; throughput GPU 2.86 / 2.97) |
| Medium orbit day: draws | 773 | 701 | 700 | 691; 693 | ≤ 160 | no |
| Medium orbit night: p95 / GPU | 16.7 / 5.14 | 9.0 / 4.62 | 8.9 / 4.58 | 9.2 / 4.31; 9.0 / 4.39 | ≤ 8.8 / ≤ 4.5 | no, by 0.1 (p95 jitter, GPU within clock noise) |
| Medium wide: p95 / CPU / GPU / draws | 22.5 / 5.61 / 6.14 / 1,068 | 9.0 / 1.46 / 5.43 / 1,218 | 9.2 / 1.49 / 4.72 / 1,224 | 9.3 / 1.45 / 5.03 / 1,348; 9.0 / 1.42 / 4.67 / 1,340 | ≤ 8.8 / ≤ 1.8 / ≤ 5.2 / ≤ 220 | CPU yes; GPU main yes, worker no (0.2); draws no |
| High orbit night: p95 / GPU p95 | 16.7 / 6.68 | 8.9 / 5.99 | 9.7 / 6.05 | 9.0 / 5.61; 9.0 / 5.63 | ≤ 8.8 / ≤ 8 | GPU yes |
| High wide: fps (vsync) | 96 (95–97) | 119 (60–119) | 120 (60–120) | 119; 120 | 120 | yes (60 = the 60 Hz window, below) |
| Low orbit day: CPU / GPU (vsync) | 2.77 / 4.90 | 1.39 / 4.79 | 1.42 / 4.09 | 1.36 / 4.63; 1.26 / 4.15 | ≤ 1.0 / ≤ 3.5 | no |
| Low wide: CPU / GPU / draws | 3.13 / 5.06 / 462 | 1.37 / 4.30 / 602 | 1.46 / 4.22 / 605 | 1.37 / 4.46 / 662; 1.32 / 4.44 / 654 | - | - |
| Throughput Medium orbit (fps) | 185 (185–186) | 280 (277–280): 1.51× | 226 (224–227): 1.22× | 226: 1.29×; 342: 1.95× | ≥ 1.8× | no (main met it at T-06) |
| Throughput Medium build / town-day (fps) | 204 / 55 | 300 / 75 | 238 / 74 | 239 / 73; 365 / 83 | - | - |
| Whole town at 783 m, High (throughput): frame / draws | 9.8 ms (102 fps), 1,363 | 9.5 ms (105 fps), 373; p99 12.0 | 9.3 ms (107 fps), 380; p99 19.6 | 10.5 ms, 789; 8.8 ms (10.4 after U-09C), 772 | ≤ 9 ms, ≤ 250 | no (0.3–0.5 ms; draws 373–380) |
| Paused still view (mirror-still, Medium / High) | fails "No mirror" (A10, as at T-06) | 0–2 frames in 20 s; 368 / 388 draws when drawn | 0 frames in 20 s; 368 / 388 | 2 frames in 20 s (U-09C); 482 / 511 draws | 0 / ≤ 0.1 | yes |
| Boot to menu (`loading.mjs` boot) | 1,166 | 449 (439–504) | 460 (348–653) | 445; 464 | ≤ 6 s | yes |
| Page → game (New game, five steps) | 34,512 (34,477–34,935) | 20,130 (20,078–20,260) | 20,856 (20,610–21,390) | 19,920; 20,956 | - | faster (−42 %) |
| Steps: land / layout / town / in view / portraits / home / Move in | 1,927 / 5,952 / 6,042 / 1,625 / 1,778 / 865 / 11,670 | 1,430 / 3,440 / 4,853 / 315 / 1,536 / 295 / 3,754 | 1,576 / 3,472 / 4,992 / 291 / 1,556 / 423 / 4,185 | 1,453 / 3,461 / 4,680 / 316 / 1,545 / 299 / 3,694; 1,560 / 3,572 / 4,749 / 309 / 1,595 / 476 / 4,151 | - | faster |
| Continue (menu → game) | 2,381 (2,362–2,567) | 740 (724–823) | 831 (816–845) | 732; 688 | - | faster |
| Longest task at entry | 191 ms (135–193) | 0 | 0 (0–521) | 0; - | - | - |
| Gameplay 60 s, Medium, 60 Hz: main-thread frame work | 3.95–4.18 | 2.47–2.57 (client thread) | - | 2.51–2.86 | - | - |
| Gameplay: GPU frame mean / p50 | 11.92–12.87 / 6.34–6.98 | 4.46–4.85 / 4.32–4.48 | - | 4.42–4.91 / 4.19–4.36 | - | - |
| Gameplay: main-thread busy | 32.7–33.9 % | 1.92–2.02 % | - | 2.0–2.3 % | - | - |
| Gameplay: Move in → game; launch → menu | 12,929 (12,383–13,006); 1,600 (1,576–1,643) | 3,558 (3,382–3,790); 930 (924–967) | - | 3,682; 940 | - | faster |
| Memory: renderer / GPU process footprint (collected) | 1,832 / 1,388 MB | 1,651 / 985 (940–1,029) MB | - | 1,662 / 933 MB | - | lower |
| Memory: JS heap / V8 heap total / GPU process RSS | 422–442 / 476–492 / 996–1,052 MB | 6.2 / 7.8–8.0 / 458–460 MB | - | 6.2 / 15.6 (renderer V8) / - | heap ≤ 300 | JS yes |
| Memory: tree RSS (sum) | 6,426–6,660 MB | 3,833–3,852 MB | - | 3,875–3,885 MB | - | lower (−42 %) |
| Fixed-step counts (`steps.mjs`, 2 runs) | home:24 768.4 (8f2ea4af), centre:60 720 (619477bb) | home:24 679.5 (0cd32454), centre:60 788.7 (1f817679), stable both runs | - | 661.7 (7b1ff228), 740.9 (f0d63321) | stable | stable; new hashes (the fix rounds changed what is drawn) |
| Sizes, gzip -9 / raw (plain release, `ci-wasm-size.sh` passes) | - | client 7.55 / 21.91 MB, shell 84,355 B, sw 19,373 B, audio 21,285 B, ml 0.44 / 1.16 MB, simworker 1.63 / 4.38 MB | same files | client 7.48 / 21.79 MB, shell 84,331 B | client ≤ 10 / 30 MB, shell ≤ 120 KB | yes |
| Edit session: built again / town shown, 13 edits | below | below | below | parity.md 1e | - | RS faster in every edit, both columns |
| Move the town (laid out again) | 5,842 (5,788–5,917) | 3,337 (3,235–3,439) | 3,346 (3,254–3,353) | 3,260 | - | faster |

Edit session (`create.mjs`, `--layout zones,streets,move --shots layout,edit`, built again / town shown, ms, median of
3; TS dev / RS worker / RS main; every session ends with the same three world faults as at T-06):

| edit | TS dev | RS worker | RS main |
|---|---|---|---|
| street | 2074 / 1520 | 1183 / 717 | 1467 / 1000 |
| street-oneway | 1444 / 908 | 1083 / 700 | 1067 / 683 |
| a one-way street made an avenue | 1636 / 1090 | 1167 / 783 | 1283 / 750 |
| remove a lot | 1908 / 1161 | 1017 / 550 | 1083 / 517 |
| undo | 1622 / 897 | 983 / 500 | 950 / 483 |
| add a home | 3080 / 1366 | 2150 / 717 | 2133 / 733 |
| move a lot | 2139 / 1432 | 1367 / 900 | 1450 / 883 |
| swap a park | 1342 / 699 | 917 / 433 | 1017 / 417 |
| remove a street with its lots | 3605 / 2886 | 2550 / 2083 | 2617 / 2000 |
| buildup-town | 2133 / 1487 | 1383 / 900 | 1533 / 867 |
| buildup-village | 1713 / 1093 | 1133 / 667 | 1250 / 600 |
| clear a street | 1644 / 930 | 1117 / 650 | 1283 / 617 |
| a street drawn with both along it | 2255 / 1489 (n2) | 2000 / 1500 | 2117 / 1417 |

These match U-11A's after columns within a frame or two; the A4 four (swap a park, undo, clear a street, remove a lot)
stay ahead of the TS.

## Worse since T-06 (beyond T-06's range)

- **Fixed in U-14 (6ea94809d): main-thread Medium orbit 335 fps (1.81×), build 353, 783 m High p99 18 ms, 0 long
  tasks; town-day stays 75 (GPU-bound; T-06's 342 and 83 came with a queue ~1 s deep).** Was:
  **RS main-thread throughput: Medium orbit 342 → 226 fps (1.95× → 1.22× the TS), build 365 → 238, town-day 83 → 74;
  interval p95 now ~17 ms.** Cause: U-09C's cap of 4 frames in flight (0a913f4b1), which waits for the GPU's work-done
  answer (about a GPU frame late) before calling the next frame. Known and chosen there (no long tasks, p99 159 → 22 ms
  at 783 m); it costs the ≥ 1.8× throughput target, which neither mode now meets (worker 1.51×). Vsync play is not
  affected.
- **RS main vsync CPU p99, Medium orbit day 2.06 (1.95–2.20) → 4.65 (2.56–12.35)**; worker went the other way (5.40 →
  3.77). Likely the same cap's wake on the main thread; not looked into.
- **Medium orbit-day vsync GPU avg, worker 4.39 (3.70–4.63) → 4.81; Medium wide worker 5.03 → 5.43.** Vsync GPU ms on
  Apple follow the GPU clock (`gpu-budget.md`); the throughput GPU of the same views is unchanged (2.84 → 2.86, wide
  7.95 → 7.98), so no real GPU cost was added.
- **Town-day throughput GPU, 11.99 (11.94–12.10) → 12.56 ms** (fps still up 73 → 75; draws 1,181 → 416). Likely U-10B's
  joined draws (6be481e8a, F16: the town view's models one draw a kind) culling less per draw; not looked into.
- **New game step 3 "town": worker 4,680 (4,667–4,799) → 4,853, main 4,749 → 4,992; Continue on the main thread 688 →
  831 ms.** Probably the joined town-view draws built at load (6be481e8a); not profiled. Page → game overall is the same
  as T-06 (20.1 / 20.9 s).
- **One RS main entry had a 521 ms long task** (1 of 3 rounds; the other two 0). Not reproduced; not looked into.
- Sizes: client gzip 7.48 → 7.55 MB (+0.9 %), within the check's 2 %.

Better since T-06: worker throughput 226 → 280 fps (CPU 1.15 → 0.79 ms, F17's skipped work, ccfa59421); draws down
everywhere (783 m 789 → 373, town-day 1,181 → 416, wide vsync 1,348 → 1,218, Low wide 662 → 602; U-10B); worker 783 m
10.5 → 9.5 ms; the paused still view draws nothing.

## Flakes and what was not run

- A window of about 7 minutes (16:21–16:28) ran at 60 Hz: vs-rs-r1's High cells and every cell of vs-rsm-r1; TS Low
  cells in two rounds also show 60 (71) fps, so it is the display's refresh, not a client. Medians stand; the ranges
  carry it.
- `low-rs-r1`: the browser closed under the wide cells ("Target page, context or browser has been closed"); re-run as
  `low-rs-r4` (the orbit cells have 4 rounds).
- Edit session round 3 failed for RS both modes: worker timed out after 120 s waiting for the world to load at the
  session's start; main timed out (30 s) clicking the "32 m" zone card radio (resolved but never stable). Re-run as r4,
  both full (13 edits). TS round 3 missed its last edit (n2 there). These are bench-side flakes or a rare load stall;
  not looked into.
- Not run (as asked): the cold Pages build, the picture pairs (U-12/U-13). Also not re-taken: the interface-at-2160p
  row, the pipeline count, `rs-setup`/`rs-newgame`/`rs-home`/creator/previews (section 1e), the land editor.
- The paused still view's "client ms a second" (U-09C's measure) was not re-taken; frames and draws are from
  `render.mjs`.
