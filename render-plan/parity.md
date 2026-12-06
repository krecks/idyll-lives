# T-06: parity and performance review (the before/after table)

Taken 2026-12-03 on `p5/review` from `feat/render-rs` e6ebd8e7c, with this review's four fixes on top (98118be8a,
d5de40a78, 11ce59d10, f3e7ce7bf). On f3e7ce7bf: the vsync, throughput and gameplay rows, sizes, the cold build and the
"fix" pictures and checks; on e6ebd8e7c: loading, the edit session, step times, `rs-home`, previews and the first
picture pass (the fixes touch none of those paths; the fix pictures match the first pass). M3 Pro, Chromium headless on
the real GPU, 1920×1080, DPR 1, 120 Hz vsync unless "throughput". The M1 refused ssh (14:13, "Connection refused"):
every build and run was on this Mac. No other agent ran; load (1-min average) before each timing step 2.6–5.8
(Spotlight indexing early on; the logs carry it a step: `bench-results/three-after/run-*.log`).

Builds: TS = the production bench build (`--prod --assets prod`, key 3870dbb09b546627a7d4, the P4c build: no TS input
changed since); TS dev server only where a tool needs it (said in the row). RS = the release bench build
(`cargo client-loader --bench`), worker mode unless "RS main" (`thread=main`). Raw rows, pictures and side-by-sides:
`bench-results/three-after/` (git-ignored; `run.sh`, `run2.sh`, `vs-table.py`, `pairs.py` beside them).

The line for a picture pair: mean ≤ 2/255 and ≤ 5 % of pixels over 8. Every pair below was looked at.

## 1. The before/after table (section 7)

Before = `bench-results/three-before` (T-00, PlayCanvas client, median of 2). After TS = the TS client today. After RS =
this build. Medians of 3 rounds, (min–max) where the rounds differ; vsync GPU ms on Apple follow the GPU clock
(`gpu-budget.md`): the full-clock numbers are the throughput rows.

### 1a. Section 7's rows

| Measure | Before (T-00) | After TS | After RS worker | After RS main | Target | Met (RS)? |
|---|---|---|---|---|---|---|
| Medium orbit day: frame p50 / p95 / p99 (vsync) | 8.3 / 17.2 / 25.0 | 8.3 / 9.3 / 16.7 | 8.3 / 9.3 / 9.3 | 8.3 / 9.0 / 9.3 | 8.3 / ≤ 8.8 / ≤ 10, no missed refresh | no missed refresh: yes; p95 9.0–9.3 is rAF jitter (TS Low the same) |
| Medium orbit day: CPU a frame | 6.11 | 4.65 (4.18–4.65) | 1.40 (1.34–1.48) | 1.38 (1.38–1.47) | ≤ 1.5 | yes |
| Medium orbit day: CPU p99 / GPU p99 | CPU p95 11.4 | 7.63 / 7.29 | 5.40 (2.06–7.28) / 6.19 | 2.06 / 6.05 | ≤ 3 / ≤ 7 | main yes; worker CPU p99 no (F17) |
| Medium orbit day: GPU avg / p95 (vsync) | 5.26 / 6.66 | 5.10 / 6.34 | 4.39 (3.70–4.63) / 5.68 | 4.23 / 5.60 | ≤ 4.2 / ≤ 5.5 | no, by 0.03–0.2 ms (A1); throughput 2.84 / 3.10 |
| Medium orbit day: draws | 782 | 772 | 691 | 693 | ≤ 160 | no (F16) |
| Medium orbit night: p95 / GPU | 20.8 / 5.48 | 16.7 / 5.34 | 9.2 / 4.31 | 9.0 / 4.39 | ≤ 8.8 / ≤ 4.5 | GPU yes; p95 jitter as above |
| Medium wide: p95 / CPU / GPU / draws | 21.1 / 7.31 / 6.56 / 1,064 | 25.0 / 6.10 / 6.19 / 1,069 | 9.3 / 1.45 / 5.03 / 1,348 | 9.0 / 1.42 / 4.67 / 1,340 | ≤ 8.8 / ≤ 1.8 / ≤ 5.2 / ≤ 220 | CPU, GPU yes; draws no (F16) |
| High orbit night: p95 / GPU p95 | 25.0 / 13.05 | 16.7 / 6.92 | 9.0 / 5.61 | 9.0 / 5.63 | ≤ 8.8 / ≤ 8 | GPU yes |
| High wide: fps | 79.9 | 95 (95–96) | 119 | 120 | 120 | yes |
| Low orbit day: CPU / GPU (vsync) | 3.24 / 4.40 | 2.74 / 4.76 | 1.36 / 4.63 (3.12–5.05) | 1.26 / 4.15 | ≤ 1.0 / ≤ 3.5 | no (F17; GPU at vsync clocks: throughput not taken on Low) |
| Throughput Medium orbit (fps) | 175 | 188 (187–190) | 226 (224–228): 1.29× | 342 (341–343): 1.95× | ≥ 1.8× | main yes; worker no (one frame in flight, FIX-P2-A) |
| Whole town at 783 m, High (throughput): frame / draws | 17.1 ms, ~1,050 | 9.7 ms (103 fps), 1,363 | 10.5 ms (95 fps), 789 | 8.8 ms (114 fps), 772; p99 157 ms | ≤ 9 ms, ≤ 250 | after U-09C (0a913f4b1, load 5–20): main 10.4 ms, p99 22 ms, 0 long tasks (was 8.9, p99 159, 113); worker 10.7 (unchanged); GPU alone 8.9: no (F18); draws no (F16) |
| Paused still view (mirror-still): draws / CPU | 0 / 0.4–0.5 | fails "No mirror" (A10); on `--scene mirror` (TS dev server) its bench draws every frame: 468 / 3.3 | 482 / 1.36; after U-09C (paused, held): 2 frames in 20 s, client 7.5–8.6 ms a second (0.06–0.07 a refresh) | 482 / 1.25; after U-09C: 2 frames in 20 s, client 7.4–8.4 ms a second | 0 / ≤ 0.1 | yes after U-09C (F15 fixed: the bench forced the frames) |
| Interface-only change at 2160p (throughput, present ms) | - | - | HUD over none +0.03 (0.584 → 0.612); map +0.41; journal +0.71 | - | ≤ 0.2 over the empty pass 14 | HUD yes; map and journal are whole panels |
| Pipelines made in play | 0 | - | 0 (Graphics switch builds 101 / 122 in 6 ms issue, 30 ms) | same | 0 | yes |
| Boot to menu ("first frame": menu drawn, cold profile) | 1,444 (10.8 s cold cache) | 1,155 | 445 | 464 | ≤ 6 s | yes |
| Page → game (New game, all five steps, `loading.mjs`) | 35,142 | 33,037 (32,744–34,146) | 19,920 (19,807–20,111) | 20,956 | - | faster |
| Steps: land / layout / town / in view / portraits / home / Move in → game | - | 1,872 / 5,733 / 5,674 / 1,419 / 1,601 / 852 / 11,085 | 1,453 / 3,461 / 4,680 / 316 / 1,545 / 299 / 3,694 | 1,560 / 3,572 / 4,749 / 309 / 1,595 / 476 / 4,151 | - | faster |
| Continue (menu → game) | - | 2,412 | 732 | 688 | - | faster |
| Long tasks at entry | - | 174 ms | 0 | - | - | - |
| Gameplay 60 s, Medium, 60 Hz (`gameplay.mjs`, 3 runs): main-thread frame work | 4.07–4.13 | 3.85–4.16 | 2.51–2.86 (client thread) | - | - | - |
| Gameplay: GPU frame mean / p50 | 8.74–8.89 / 6.15 | 12.05–13.15 / 6.39–6.85 (spikes to 335) | 4.42–4.91 / 4.19–4.36 | - | - | - |
| Gameplay: main-thread busy | - | 32.9–34.2 % | 2.0–2.3 % | - | - | - |
| Gameplay: Move in → game; launch → menu | - | 13,142 (13,052–13,341); 1,603 | 3,682 (3,363–3,967); 940 | - | - | - |
| Memory: renderer footprint / GPU process footprint (collected, 30 s) | - | 1,906 / 1,396 MB | 1,662 / 933 MB | - | - | lower |
| Memory: JS heap / renderer V8 / GPU process gpu | 300 / - / VRAM ~710 | 402–481 (steady mean) / 284 / 1,301 MB | 6.2 / 15.6 / 789 MB | - | heap ≤ 300 (sum of wasm memories + JS heaps) | JS yes; wasm memories not read (A11) |
| Memory: tree RSS (sum) | - | 6,480–6,816 MB | 3,875–3,885 MB | - | - | lower |
| Fixed-step counts (`steps.mjs`) | - | home:24 768.4, centre:60 720, hashes stable | home:24 661.7 (7b1ff228), centre:60 740.9 (f0d63321), stable both runs | - | same counts, new baseline | baseline taken |
| Sizes (gzip -9 / raw) | - | JS + CSS 1.73 / 5.53 MB, sim wasm 4.48 MB raw, sound wasm 0.36 MB raw | release (`tools/ci-wasm-size.sh`, passes): client 7.48 / 21.79 MB (baseline 7.35: +1.7 %), shell 84,331 B, sw 19,408 B, audio 21,280 B, ml 0.44 / 1.16 MB, simworker 1.63 / 4.39 MB | same files | client ≤ 10 / 30 MB, shell ≤ 120 KB | yes |
| Cold Pages build (`cargo site`, fresh `target/`, `LL_WASM_CACHE=0`) | - | - | this Mac (M1 unreachable): 7 min 24 s (site 374 s after the tools' build; load 3.0) | - | - | - |
| Look | - | - | section 2 | - | every set within the line | no: see section 2 and 4 |

### 1b. Every vsync row (village, 20 s after 8 s, 3 rounds)

| pose | preset | diag | client | rounds | fps | frame p50/p95/p99 | CPU avg | CPU p99 | GPU avg | GPU p95 | GPU p99 | draws |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| mirror-still | Medium | none | RS worker | 3 | 120 (118–120) | 8.3 / 9.2 / 9.3 | 1.36 (1.26–1.40) | 1.93 (1.76–1.96) | 5.03 (4.09–5.11) | 6.10 (5.68–6.83) | 6.35 (6.10–7.20) | 482 (481–482) |
| mirror-still | Medium | none | RS main | 3 | 120 (120–120) | 8.3 / 9.1 / 9.3 | 1.25 (1.23–1.30) | 1.69 (1.69–1.74) | 4.51 (4.49–4.51) | 5.82 (5.75–5.86) | 6.21 (6.19–6.24) | 482 (481–482) |
| orbit-day | Medium | none | TS | 3 | 117 (115–118) | 8.3 / 9.3 / 16.7 | 4.65 (4.18–4.65) | 7.63 (6.79–7.97) | 5.10 (5.01–5.11) | 6.34 (6.19–6.52) | 7.29 (7.12–7.69) | 772 (771–773) |
| orbit-day | Medium | none | RS worker | 3 | 120 (119–120) | 8.3 / 9.3 / 9.3 | 1.40 (1.34–1.48) | 5.40 (2.06–7.28) | 4.39 (3.70–4.63) | 5.68 (5.30–6.93) | 6.19 (5.90–7.37) | 691 (691–703) |
| orbit-day | Medium | none | RS main | 3 | 120 (120–120) | 8.3 / 9.0 / 9.3 | 1.38 (1.38–1.47) | 2.06 (1.95–2.20) | 4.23 (3.96–4.45) | 5.60 (5.50–5.80) | 6.05 (5.95–6.26) | 693 (687–696) |
| orbit-night | Medium | none | TS | 3 | 107 (106–110) | 8.3 / 16.7 / 25.0 | 4.86 (4.51–4.98) | 7.76 (7.64–7.91) | 5.34 (5.31–5.47) | 6.62 (6.54–7.41) | 7.55 (7.54–8.86) | 803 (803–803) |
| orbit-night | Medium | none | RS worker | 3 | 119 (119–120) | 8.3 / 9.2 / 9.3 | 1.44 (1.37–1.54) | 2.25 (1.98–2.38) | 4.31 (4.09–5.03) | 6.11 (5.66–6.65) | 6.37 (6.08–7.18) | 715 (711–720) |
| orbit-night | Medium | none | RS main | 3 | 120 (120–120) | 8.3 / 9.0 / 9.3 | 1.38 (1.34–1.42) | 2.09 (1.95–5.00) | 4.39 (4.31–4.51) | 5.62 (5.53–5.83) | 6.06 (6.05–6.20) | 722 (716–723) |
| wide | Medium | none | TS | 3 | 97 (94–100) | 8.3 / 25.0 / 25.9 | 6.10 (5.65–6.17) | 9.09 (8.19–10.20) | 6.19 (6.10–6.46) | 6.84 (6.34–8.08) | 7.04 (6.98–9.45) | 1069 (1069–1070) |
| wide | Medium | none | RS worker | 3 | 119 (119–120) | 8.3 / 9.3 / 9.3 | 1.45 (1.38–1.49) | 2.31 (2.15–6.02) | 5.03 (4.72–5.26) | 6.13 (5.66–6.66) | 6.33 (6.05–7.00) | 1348 (1343–1357) |
| wide | Medium | none | RS main | 3 | 120 (120–120) | 8.3 / 9.0 / 9.3 | 1.42 (1.35–1.42) | 2.52 (2.06–4.69) | 4.67 (4.64–4.72) | 5.65 (5.64–5.73) | 6.07 (5.94–6.09) | 1340 (1338–1357) |
| mirror-still | High | none | RS worker | 3 | 120 (119–120) | 8.3 / 8.7 / 9.3 | 1.26 (1.25–1.49) | 1.77 (1.71–2.05) | 4.39 (4.19–4.99) | 5.70 (5.67–6.73) | 6.34 (6.23–7.33) | 511 (510–511) |
| mirror-still | High | none | RS main | 3 | 120 (120–120) | 8.3 / 8.9 / 9.3 | 1.33 (1.22–1.40) | 1.83 (1.60–1.84) | 4.12 (3.99–4.25) | 5.38 (5.36–5.73) | 6.00 (5.97–6.31) | 510 (510–510) |
| orbit-day | High | none | TS | 3 | 113 (110–117) | 8.3 / 16.1 / 16.8 | 4.92 (4.26–4.92) | 8.75 (7.41–8.82) | 5.21 (5.12–5.22) | 6.70 (6.68–6.90) | 8.06 (7.58–8.16) | 781 (781–781) |
| orbit-day | High | none | RS worker | 3 | 119 (119–119) | 8.3 / 9.2 / 9.3 | 1.35 (1.34–1.50) | 4.16 (2.50–5.62) | 4.24 (4.21–4.80) | 5.72 (5.44–6.09) | 6.28 (5.86–6.46) | 725 (718–734) |
| orbit-day | High | none | RS main | 3 | 120 (120–120) | 8.3 / 9.0 / 9.3 | 1.42 (1.41–1.45) | 2.30 (2.01–4.52) | 4.27 (4.25–4.34) | 5.64 (5.54–5.73) | 6.14 (6.03–6.29) | 730 (728–731) |
| orbit-night | High | none | TS | 3 | 108 (108–109) | 8.3 / 16.7 / 25.0 | 4.92 (4.72–5.04) | 8.27 (7.96–8.29) | 5.25 (5.22–5.40) | 6.92 (6.77–6.97) | 8.04 (7.87–8.05) | 813 (813–813) |
| orbit-night | High | none | RS worker | 3 | 119 (119–119) | 8.3 / 9.0 / 9.3 | 1.37 (1.37–1.38) | 2.10 (2.06–4.88) | 4.28 (4.28–4.35) | 5.61 (5.51–5.72) | 6.31 (6.24–6.39) | 757 (754–762) |
| orbit-night | High | none | RS main | 3 | 120 (120–120) | 8.3 / 9.0 / 9.3 | 1.46 (1.44–1.48) | 5.72 (2.18–6.12) | 4.38 (4.18–4.49) | 5.63 (5.48–5.75) | 6.27 (6.13–6.32) | 760 (749–766) |
| wide | High | none | TS | 3 | 95 (95–96) | 8.3 / 25.0 / 25.9 | 6.21 (6.00–6.26) | 8.97 (8.95–13.03) | 6.42 (6.40–6.44) | 6.86 (6.85–6.95) | 7.54 (7.49–7.61) | 1092 (1092–1093) |
| wide | High | none | RS worker | 3 | 119 (119–119) | 8.3 / 9.0 / 9.3 | 1.52 (1.42–1.58) | 6.15 (2.51–6.42) | 4.82 (4.75–5.33) | 5.91 (5.66–6.70) | 7.06 (6.10–7.16) | 1347 (1342–1360) |
| wide | High | none | RS main | 3 | 120 (120–120) | 8.3 / 9.0 / 9.2 | 1.47 (1.39–1.54) | 5.83 (2.22–6.28) | 4.75 (4.69–5.03) | 5.80 (5.40–6.62) | 6.18 (5.80–7.31) | 1345 (1343–1349) |

### 1c. Throughput rows (`--throughput`, 20 s after 12 s, 3 rounds)

| pose | preset | diag | client | rounds | fps | frame p50/p95/p99 | CPU avg | CPU p99 | GPU avg | GPU p95 | GPU p99 | draws |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| build | Medium | none | TS | 3 | 207 (203–208) | 3.0 / 9.4 / 56.8 | 3.97 (3.95–4.00) | 60.14 (59.16–63.58) | 4.25 (4.21–4.25) | 4.82 (4.80–4.84) | 5.01 (4.90–5.05) | 637 (637–637) |
| build | Medium | none | RS worker | 3 | 239 (237–241) | 4.2 / 4.3 / 4.6 | 0.79 (0.77–0.80) | 1.04 (1.01–1.04) | 2.68 (2.65–2.69) | 2.77 (2.73–2.80) | 2.97 (2.86–2.97) | 567 (565–567) |
| build | Medium | none | RS main | 3 | 365 (362–365) | 2.7 / 3.0 / 11.7 | 1.74 (1.68–1.79) | 2.99 (2.98–3.14) | 2.74 (2.73–2.76) | 2.90 (2.87–3.21) | 2.98 (2.92–3.30) | 571 (563–572) |
| orbit-day | Medium | none | TS | 3 | 188 (187–190) | 3.8 / 11.5 / 39.2 | 4.51 (4.51–4.58) | 39.39 (38.40–41.06) | 4.57 (4.54–4.59) | 5.29 (5.20–5.34) | 6.10 (5.99–6.39) | 735 (735–736) |
| orbit-day | Medium | none | RS worker | 3 | 226 (224–228) | 4.4 / 4.8 / 5.0 | 1.15 (1.14–1.20) | 1.56 (1.56–1.60) | 2.84 (2.80–2.86) | 3.10 (3.05–3.11) | 3.23 (3.15–3.23) | 651 (649–658) |
| orbit-day | Medium | none | RS main | 3 | 342 (341–343) | 2.7 / 3.6 / 11.1 | 2.05 (2.04–2.12) | 7.52 (7.08–7.75) | 2.92 (2.91–2.94) | 3.21 (3.16–3.26) | 3.40 (3.34–3.55) | 651 (651–654) |
| town-day | Medium | none | TS | 3 | 56 (54–56) | 17.7 / 17.8 / 39.6 | 0.45 (0.40–0.45) | 5.05 (4.58–5.91) | 27.14 (26.89–29.83) | 37.24 (36.44–53.22) | 38.75 (36.84–54.89) | 49 (49–49) |
| town-day | Medium | none | RS worker | 3 | 73 (72–73) | 13.4 / 16.8 / 17.1 | 1.30 (1.29–1.38) | 5.92 (5.90–6.22) | 11.99 (11.94–12.10) | 14.76 (14.68–14.82) | 15.13 (14.76–15.14) | 1181 (1180–1183) |
| town-day | Medium | none | RS main | 3 | 83 (81–83) | 11.7 / 14.9 / 29.5 | 8.42 (7.86–8.88) | 15.08 (14.95–15.79) | 12.24 (11.92–12.48) | 14.83 (14.73–14.87) | 14.85 (14.78–22.35) | 1163 (1163–1185) |
| wide 400 m | Medium | none | TS | 3 | 100 (100–101) | 6.4 / 26.3 / 75.7 | 8.06 (7.97–8.08) | 65.89 (65.25–70.66) | 11.76 (11.60–11.78) | 12.52 (12.18–12.63) | 12.92 (12.73–12.99) | 1126 (1125–1126) |
| wide 400 m | Medium | none | RS worker | 3 | 103 (99–104) | 9.5 / 10.3 / 11.1 | 1.73 (1.72–1.86) | 7.73 (6.91–9.99) | 7.95 (7.93–8.31) | 8.51 (8.40–9.96) | 8.86 (8.85–11.47) | 946 (945–960) |
| wide 400 m | Medium | none | RS main | 3 | 126 (124–126) | 1.5 / 15.2 / 164.9 | 7.02 (6.78–7.04) | 155.34 (150.91–161.77) | 8.05 (7.99–8.05) | 8.69 (8.66–8.69) | 9.01 (8.94–9.18) | 941 (940–949) |
| wide 783 m | Medium | none | TS | 3 | 106 (106–107) | 6.9 / 23.7 / 44.0 | 7.89 (7.77–7.93) | 44.21 (42.22–47.78) | 10.83 (10.69–10.84) | 11.46 (11.15–11.60) | 11.88 (11.69–11.91) | 1334 (1333–1334) |
| wide 783 m | Medium | none | RS worker | 3 | 97 (97–98) | 10.2 / 10.9 / 13.0 | 1.78 (1.71–1.81) | 9.85 (8.73–10.08) | 8.58 (8.50–8.59) | 9.09 (9.07–9.11) | 9.39 (9.32–9.39) | 765 (760–775) |
| wide 783 m | Medium | none | RS main | 3 | 120 (117–121) | 1.2 / 16.7 / 171.5 | 7.26 (7.24–7.53) | 170.02 (165.94–171.41) | 8.56 (8.51–8.66) | 9.19 (9.17–9.28) | 9.44 (9.43–9.46) | 765 (756–785) |
| build | High | none | TS | 3 | 204 (204–205) | 3.0 / 10.1 / 55.7 | 4.01 (3.98–4.08) | 60.02 (56.52–62.84) | 4.27 (4.24–4.28) | 4.86 (4.80–4.86) | 5.01 (4.98–5.07) | 637 (637–637) |
| build | High | none | RS worker | 3 | 235 (234–236) | 4.2 / 4.5 / 4.9 | 0.80 (0.80–0.82) | 1.12 (1.10–1.15) | 2.75 (2.73–2.76) | 2.85 (2.84–2.86) | 3.07 (3.05–3.15) | 587 (587–587) |
| build | High | none | RS main | 3 | 355 (353–356) | 2.8 / 3.1 / 6.4 | 1.78 (1.68–1.87) | 3.10 (3.09–3.12) | 2.83 (2.82–2.83) | 2.98 (2.95–2.98) | 3.09 (3.04–3.61) | 585 (585–587) |
| orbit-day | High | none | TS | 3 | 184 (184–187) | 3.8 / 10.9 / 38.5 | 4.65 (4.59–4.66) | 40.99 (40.15–41.50) | 4.63 (4.58–4.63) | 5.46 (5.45–5.52) | 6.68 (6.62–6.74) | 737 (737–738) |
| orbit-day | High | none | RS worker | 3 | 219 (215–219) | 4.5 / 5.1 / 5.6 | 1.22 (1.21–1.23) | 1.68 (1.65–1.74) | 2.95 (2.95–2.99) | 3.32 (3.27–3.56) | 3.64 (3.61–3.97) | 684 (682–686) |
| orbit-day | High | none | RS main | 3 | 340 (334–344) | 2.7 / 3.9 / 13.6 | 2.06 (1.99–2.11) | 7.36 (6.04–8.44) | 3.03 (3.02–3.07) | 3.50 (3.36–3.52) | 4.03 (3.99–4.20) | 669 (667–670) |
| town-day | High | none | TS | 3 | 56 (54–56) | 17.7 / 17.8 / 36.6 | 0.45 (0.40–0.45) | 5.00 (4.75–5.17) | 28.73 (28.01–28.94) | 42.76 (39.25–43.83) | 43.06 (41.93–44.66) | 49 (49–49) |
| town-day | High | none | RS worker | 3 | 72 (71–72) | 13.6 / 17.3 / 17.7 | 1.37 (1.37–1.40) | 6.15 (6.11–6.39) | 12.21 (12.10–12.34) | 15.35 (15.16–15.35) | 15.66 (15.22–15.66) | 1182 (1181–1222) |
| town-day | High | none | RS main | 3 | 82 (81–82) | 11.8 / 15.4 / 30.5 | 8.05 (7.67–8.68) | 15.80 (15.33–19.96) | 12.25 (12.12–12.62) | 15.30 (15.22–15.50) | 16.47 (15.25–22.06) | 1186 (1163–1192) |
| wide 400 m | High | none | TS | 3 | 96 (95–98) | 7.1 / 27.8 / 60.0 | 8.45 (8.34–8.66) | 53.22 (51.18–54.53) | 11.99 (11.81–12.07) | 12.90 (12.62–13.47) | 13.67 (13.46–14.04) | 1154 (1154–1155) |
| wide 400 m | High | none | RS worker | 3 | 100 (100–101) | 9.9 / 10.8 / 11.6 | 2.03 (1.99–2.04) | 9.22 (7.42–9.66) | 8.24 (8.08–8.24) | 8.96 (8.79–8.97) | 9.37 (9.13–9.39) | 962 (950–966) |
| wide 400 m | High | none | RS main | 3 | 123 (120–123) | 1.2 / 44.3 / 156.6 | 7.36 (7.15–7.46) | 157.19 (144.86–166.05) | 8.24 (8.23–8.37) | 9.09 (8.92–9.33) | 9.39 (9.24–9.72) | 948 (948–952) |
| wide 783 m | High | none | TS | 3 | 103 (102–105) | 7.4 / 24.0 / 43.6 | 8.21 (8.11–8.30) | 35.05 (31.34–35.98) | 11.01 (10.95–11.06) | 11.83 (11.76–12.04) | 12.50 (12.50–12.60) | 1363 (1362–1364) |
| wide 783 m | High | none | RS worker | 3 | 95 (94–96) | 10.4 / 11.4 / 12.1 | 2.02 (2.02–2.07) | 8.75 (7.43–10.20) | 8.76 (8.70–8.83) | 9.47 (9.36–9.66) | 9.82 (9.69–9.89) | 789 (763–796) |
| wide 783 m | High | none | RS main | 3 | 114 (113–116) | 1.2 / 72.0 / 157.0 | 8.17 (7.46–8.24) | 154.22 (148.66–160.63) | 8.84 (8.74–8.90) | 9.68 (9.64–9.93) | 9.88 (9.87–10.32) | 772 (760–786) |

### 1d. Low, with and without the woods (vsync)

| pose | preset | diag | client | rounds | fps | frame p50/p95/p99 | CPU avg | CPU p99 | GPU avg | GPU p95 | GPU p99 | draws |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| orbit-day | Low | none | TS | 3 | 120 (120–120) | 8.3 / 8.9 / 9.3 | 2.74 (2.63–3.05) | 4.31 (4.27–4.85) | 4.76 (4.24–4.91) | 6.25 (6.11–6.26) | 7.16 (6.99–7.19) | 370 (370–371) |
| orbit-day | Low | none | RS worker | 3 | 119 (119–120) | 8.3 / 9.0 / 9.3 | 1.36 (1.22–1.45) | 2.00 (1.86–2.12) | 4.63 (3.12–5.05) | 5.81 (4.38–6.77) | 6.18 (5.38–7.22) | 393 (392–402) |
| orbit-day | Low | none | RS main | 3 | 120 (120–120) | 8.3 / 9.3 / 9.3 | 1.26 (1.24–1.30) | 1.75 (1.72–1.83) | 4.15 (3.43–4.42) | 5.82 (5.44–5.90) | 6.18 (5.95–6.22) | 383 (373–397) |
| orbit-day | Low | nowoods | TS | 3 | 120 (120–120) | 8.3 / 8.9 / 9.3 | 2.64 (2.64–2.99) | 4.25 (3.65–4.95) | 4.86 (4.34–4.89) | 6.23 (6.13–6.30) | 7.07 (6.91–7.32) | 371 (371–371) |
| orbit-day | Low | nowoods | RS worker | 3 | 119 (119–120) | 8.3 / 9.3 / 9.3 | 1.18 (1.13–1.28) | 1.77 (1.74–1.85) | 4.08 (3.87–4.43) | 5.57 (5.43–5.81) | 6.08 (5.94–6.14) | 390 (375–401) |
| orbit-day | Low | nowoods | RS main | 3 | 120 (120–120) | 8.3 / 9.3 / 9.3 | 1.25 (1.20–1.37) | 1.79 (1.61–1.94) | 4.30 (3.97–4.55) | 5.81 (5.65–5.91) | 6.13 (6.11–6.26) | 392 (388–395) |
| wide | Low | none | TS | 3 | 119 (119–119) | 8.3 / 9.0 / 9.3 | 3.09 (3.03–3.39) | 4.93 (4.63–5.11) | 4.95 (4.70–5.18) | 6.12 (6.09–6.12) | 6.57 (6.44–6.70) | 462 (462–463) |
| wide | Low | none | RS worker | 3 | 119 (119–120) | 8.3 / 9.3 / 9.3 | 1.37 (1.26–1.42) | 2.11 (1.90–2.42) | 4.46 (3.19–4.51) | 5.76 (4.50–5.86) | 6.26 (5.22–6.36) | 662 (657–667) |
| wide | Low | none | RS main | 3 | 120 (120–120) | 8.3 / 9.3 / 9.3 | 1.32 (1.26–1.36) | 2.22 (1.79–2.93) | 4.44 (3.70–4.60) | 5.66 (5.40–5.93) | 6.18 (6.02–6.26) | 654 (651–662) |
| wide | Low | nowoods | TS | 3 | 119 (119–119) | 8.3 / 9.0 / 9.3 | 3.16 (3.00–3.39) | 4.88 (4.61–4.95) | 5.04 (4.71–5.18) | 6.08 (6.08–6.11) | 6.61 (6.52–6.76) | 463 (462–463) |
| wide | Low | nowoods | RS worker | 3 | 119 (119–119) | 8.3 / 9.3 / 9.3 | 1.35 (1.32–1.40) | 2.09 (1.96–2.86) | 4.81 (3.96–5.02) | 6.04 (5.41–6.68) | 6.30 (5.83–7.07) | 656 (655–664) |
| wide | Low | nowoods | RS main | 3 | 120 (120–120) | 8.3 / 9.3 / 9.3 | 1.38 (1.33–1.42) | 2.92 (2.04–3.27) | 4.32 (3.31–4.83) | 5.92 (5.21–6.04) | 6.30 (5.72–6.39) | 657 (650–662) |

### 1e. Other times (RS worker / RS main; TS where it has one)

- New game, `rs-setup` (27 checks, fix build): land 1,576, layout 2,755, town 3,993, build again 4,174, cards 411,
  faces 1,212, move in 2,839 ms (base build main thread: 1,642 / 2,870 / 3,916 / 4,145 / 452 / 1,120 / 3,359).
- `rs-newgame` (12/12 both): game up 6.9 s, back 180 ms, Continue 730 / 807 ms, New game again 4.26 / 4.64 s.
- Step 5 `rs-home`: relots TS 756–956 ms, RS 501–635 (worker) / 550–618 (main); busy / frame idle / stage list TS 4.47 /
  4.59 / 4.72 ms, RS 0.30 / 0.99 / 0.90 (worker), 2.25 / 3.34 / 3.05 (main).
- Creator (`creator-dev-2`, TS dev): open 509 / 144 ms, home 302 / 134 ms, Move in 12,298 / 3,759 ms (TS / RS).
- Previews: 118 portraits 700 / 717 ms, 8 items 267 ms.
- Edit session (built again / town shown, ms; TS dev / RS worker / RS main):

| edit | TS dev | RS worker | RS main |
|---|---|---|---|
| street | 2032/1479 | 1217/750 | 1500/1033 |
| street-oneway | 1411/865 | 1083/700 | 1083/700 |
| a one-way street made an avenue | 1603/1060 | 1183/800 | 1400/783 |
| remove a lot | 1951/1190 | 1517/1050 | 1567/983 |
| undo | 1619/899 | 1450/983 | 1417/950 |
| add a home | 3124/1403 | 2633/1217 | 2567/1150 |
| move a lot | 2171/1462 | 1800/1333 | 1833/1283 |
| swap a park | 1330/692 | 1333/867 | 1417/817 |
| remove a street with its lots | 3624/2910 | 2467/2000 | 2533/1917 |
| buildup-town | 2173/1523 | 1750/1267 | 1867/1200 |
| buildup-village | 1778/1162 | 1550/1083 | 1667/1017 |
| clear a street | 1653/969 | 1533/1067 | 1667/983 |
| a street drawn with both along it | 2235/1496 | 1917/1417 | 1967/1483 |

Move the town: TS 5,878 ms, RS 3,260 ms. The same three world faults on both. Built again is faster on RS in every edit but swap a park (equal); town shown is slower on RS for swap a park, undo and clear a street (A4).


## 2. Pictures: every set, TS against RS

In = inside the line. Counts are pairs; the worst pair a set is given. "fix" = taken again on the fix build f3e7ce7bf.

| Set | Builds | Pairs in / out | Worst pairs, cause |
|---|---|---|---|
| Reference, soft (Medium) | TS prod / RS (and fix) | 3 / 0 | 0.78–0.89 / 1.5–1.9 % |
| Reference, classic / albedo / normals (Medium) | TS prod / RS | 9 / 0 | ≤ 1.44 / 2.3 % |
| Reference, soft, High | TS prod / RS | 3 / 0 | ≤ 0.94 / 2.3 % |
| Reference, soft, Low | TS prod / RS | 1 / 2 | ref-8 1.02 / 5.3, ref-8-up 1.05 / 5.4: F2 |
| Render shots, Low / Medium / High × play set, town-day, town at 783 m, garden at night, orbit day/night, wide, build (51) | TS prod / RS fix | 43 / 8 | town-day all presets (A2); Low play, up, orbit, build (F2); Medium build-day-0 (F1). Worker and main thread pictures identical (0.00) |
| P2's 36 poses + signals and birds (Medium) | TS prod / RS fix | 39 / 1 | town-day 3.17 / 8.6 (A2); next worst day-east-13 1.67 / 4.1 |
| Light, outside / inside / basement at 8:00 and 22:00 | TS prod / RS, both threads, and fix | 6 / 0 each | ≤ 1.76 / 3.8 % (fix) |
| `rs-fit` (46 checks) / `rs-storeys` (15) | RS, both threads, and fix | all pass | fit pairs against `ts-fit` (dev) 12–46: A6; storeys 3.7–4.1: A7 |
| Dev pages (37) | TS dev / RS | 18 / 19; after U-10A 35 / 2 | F14 fixed (U-10A); A7 (previews-stage) |
| New game steps 1–5 + lot, 1920 and 740 | TS prod / RS (and fix) | as P4d to the hundredth: step 1 3.20, step 2 3.14, step 3 4.98, step 4 4.55–5.62, step 5 4.02–5.66 mean | F7, A3, A7, A8 |
| Edit session (13 edits, 90 pictures) | TS dev / RS both threads | 0 / 90 (3.8–12.4 mean) | 740 panel scroll (A8), paving (A2), F8 |
| Creator (identity, look, traits, perks, bonds, step 5, game) | TS dev / RS | 0 / 7 | F9 plus the stage town's framing; game shot another household's resident (A7) |
| `land.mjs` | TS dev / RS both threads | no faults either | - |
| Previews | RS both threads | 4 / 4 ok; 118 portraits 700 / 717 ms, 8 items 267 ms | - |
| `rs-setup` 27, `rs-newgame` 12 | RS both threads (setup also fix) | all pass | - |


## 3. The knobs of 3.1 on Low

Read in the code (where each Low value is taken) and run on Low (`render.mjs` Low rows above, the Low pictures in 2,
`rs-graphics.mjs --to low` in both thread modes).

| Knob | Low | Where the Rust client applies it | Checked how | Result |
|---|---|---|---|---|
| `shadowMapSize` | 1024 | `render/src/sun_shadow.rs` | code, Low shots | ok |
| `shadowRate` | 15 Hz | the budgeter's policy, `sun_shadow.rs` | code; Low rows 8–9 shadow draws | ok |
| `msaaSamples` | 1 | the pipelines' key | code; switch to Low builds 101 pipelines (Medium 122) | ok |
| `anisotropy` | 4 | samplers | code | ok |
| `clusteredLamps` | - | dropped (OD-12) | - | as planned |
| `lampShadows` / rate | 0 at 15 Hz | `render/src/lamp_shadow.rs` | code | ok |
| `mirrors` / scale / rate | 1 / 0.4 / 10 Hz | `render/src/mirrors.rs` | code | ok |
| `lightingStep` | 10 game min | `lot_view.rs` (lighting) | code | ok |
| `lawnDensity`, `grass` | 0.5; 45 m, 0.5, nearest | the nature layout, `lot_view.rs` (grass) | code, Low shots (lawn) | ok; Low's lawn shadow patch differs (difference F2) |
| `woodsCell` | - | dropped: per-instance cull | Low rows with `?diag=nowoods`: RS GPU 4.08 against 4.63 ms (orbit, worker), 4.81 against 4.46 (wide): inside the rounds' spread (vsync clocks); draws ±10 | the woods' cost on Low is below what vsync rows can tell; no throughput row taken on Low |
| `landscapeShadows`, `streetShadows`, `characterShadows` | off | per-view cull masks (`lot_view.rs`) | code; Low shadow draws 8 | ok |
| `mergedObjectShadows` | - | dropped (6.6 §11): indirect instanced shadow draws | Low shadow draws 8 (TS Low 0 in its own count) | as planned |
| `streetLod` | 1 | the nature/street layout | code | ok |
| `holdStillFrames` | on | `frame.rs` | `gameplay.mjs`: RS draws p50 0 in play (frames held) | ok |
| `ambientRange` | 0 m | was never applied | code: `Motion::set_ambient_range` had no caller | **fault, fixed** (98118be8a): Medium and High played no idle clip (fans) and stepped clocks by 5 min, as Low does |
| `birds` | 6 within 18 m | `lot_view.rs` (birds) | code | ok |
| `residentRadius` | 90 m | `lot_view.rs` | code | ok |
| `openWorld` (stream, farCull, woodsFar, flowersFar, tiles, far) | 0.7, 450, 400, 120, 150–350, 1800 | `lot_view.rs` (roam), `plants.rs` | code | ok |
| `leanTargets` | lean | unused: rg11b10 on every preset | - | accepted (owner 2026-11-29) |
| `contactShading`, `cloudShadows`, `finishLayers` | off | the prepass, sky, finish | code, Low shots | ok |
| `cameraSensitivity` (setting) | - | was never applied | code: `set_sensitivity` had no caller | **fault, fixed** (11ce59d10) |
| Graphics switch to Low in play | - | `rs-graphics.mjs --to low` | worker and main: switch 3.3 s (long tasks 151/288 ms), back 3.3 s; shading switch live | the check "switched equals a page started on Low" fails: draws 354 against 295, picture 13.9 mean. The fresh page opened on Ground, the switched one on Floor 1, live residents moved: not settled whether anything else differs (difference T9) |


## 4. Every remaining difference

Kinds: **F** fault in the Rust client (open unless "fixed"); **T** the TS's own fault, not copied; **A** accepted
(owner decision, or a tool limit: said which).

Fixed in this review (each a few lines; `nextest -p client -p client-scene -p client-render` 906 passed, clippy on the
client native, with `bench,dev` and for wasm32 clean):

| # | Difference | Cause | Commit |
|---|---|---|---|
| X1 | Fans' idle clips never played, clocks stepped 5 min on Medium and High | `Motion::set_ambient_range` had no caller; the lot's contents now take the preset's `ambientRange` | 98118be8a |
| X2 | Traffic lights' lenses glowed the same by day and night | `Signals::set_night` had no caller; the street update gives it the lamps' state | d5de40a78 |
| X3 | The Camera sensitivity setting did nothing | `Play::set_sensitivity` had no caller; set from the session's settings each frame | 11ce59d10 |
| X4 | Walk mode drew the walker's own body around the camera | `Characters::set_unseen` had no caller; Walk view sets it (and clears it) | f3e7ce7bf |

Open:

| # | Kind | Difference | Cause | Where seen |
|---|---|---|---|---|
| F1 | F fixed (U-09B 1203e45d3) | Build mode's grid much stronger than the TS's (Medium build-day-0 1.45 / 5.1 % OUT → 1.36 / 4.3 in) | the grid's filtering: lines smeared over a pixel either side and their colour thinned linearly; the TS's texture is read as sRGB (colour `cover^2.2`). Both draw it over the ground floor's floors (0.03 over 0.01) | render shots |
| F2 | F fixed (U-09B e9da8234d) | Low: hedge tops flat and darker, a lawn shadow patch (Low play/up/orbit/build now 0.94–1.14 / 3.0–4.5 in; ref-8 0.82 / 3.5, ref-8-up 0.85 / 3.6) | the lot's hedges were the street's model, its far version on Low, not casting; the TS's are the garden decor's full model, casting | ref Low, render Low |
| F3 | F | Clicking a neighbouring building in play does nothing (TS: its card and a pin) | `play.rs` `building_at` returns None (shortcut: no pick boxes for the street's houses) | code; **fixed U-09A `0184563c5`**: each other lot's house a prism to its roof; worker+main: card "The Jiangs" + pin |
| F4 | F | No door or gate sounds, no hand put to the leaf | the renderer keeps no list of doors that moved (`play.rs`, `street.rs` shortcuts) | code; **fixed U-09A `7f95bcabe`**: house doors swing (they did not at all), hand to leaf, doorOpen/doorClose heard; worker sound list + unit tests; **U-10E**: main thread checked too (doorOpen/doorClose heard as a resident is walked through the front door, worker and main); a leaf pictured swinging open and shut with the walls up (`bench-results/u10e/door-swing-sheet.png`) |
| F5 | F | Food and dishes cannot be picked | R-11's picking has no boxes for them (`play.rs` shortcut) | code; **fixed U-09A `94fefe983`**: the items' pick boxes; worker+main: plate and cake open their pie menu |
| F6 | F | Doves never sit on a roof ridge; birds sit still on a swaying branch | roofs not in the birds' perches; wind sway not read (`birds.rs`) | code; **fixed U-09A `6d6c2b5f2`**: roof ridge from the drawn roof (doves while it is drawn, town view), sway from `wind_sway_at`; ridge of 5 perches logged in game; **U-10E `0e7732d7a`**: the RS drew the viewed house's roof only from the town view (past 120 m, the doves specks there); now with the walls up past 15 m over the storeys in view (TS `roofVisible`) and the doves' ridge with it: two collared doves pictured on the ridge at 24 m (`bench-results/u10e/dove-ridge-crop.png`) ; **U-11C `fa42aee25`**: the TS's rule exactly (`roofShown() && storey >= 0`, `roofVisible` also from a walker's eyes): doves on the ridge with the walls up at 30 m on both (`bench-results/u11c/dove-walls-up-ts-rs.png`) |
| F7 | F fixed (U-09B 83c8beea3) | "≈" drawn as "~"; the monospace world code's glyphs spaced unevenly | "≈" now two of Inter's tildes (the TS's is the system font's); the mono line keeps Inter's advances evenly apart in the cells' width (no mono face shipped: glyph shapes stay Inter's) | step 2, step 1 pairs | **U-11D `f6904d391`**: "≈" and the world code (SF Mono) drawn by the browser, as the TS; weights at the TS's (`83bc9bb2c`)
| F8 | F fixed (U-09B 4d6728a2b) | Editor hint without the inline Esc key cap; Redo without its icon | the hint a wrapping row of words with an Esc cap; Redo's icon Undo's mirrored (`Drawing::mirrored`); the hint wraps a word earlier than the TS's | session pairs |
| F9 | F fixed (U-09B 8777b77a9) | Creator's Look pane: rows spaced wider than the TS's | the kit's slider 24 px high against Chrome's 16 px range with 2 px margins | creator pairs (10–15 mean: also the stage behind) |
| F10 | F | Reduce motion does not stop the wind (only `?still`) | `lot_view.rs` shortcut | code; **fixed U-09A `1b188f42c`**: the setting or the system's preference stills wind, grass, clouds, water, fires/screens, ring, birds, camera flights; worker+main: 0 % pixels moved in 2 s; **U-10E `44513125e`**: the clouds and the water keep their own clocks (TS `sky.drift(dt)` skipped while calm): no jump at the switch (worker: 0.56 / 0.43 % of pixels across the switch on, 0.55 / 0.60 % off, against 0.53 / 0.60 % in 400 ms without one) |
| F11 | F fixed (U-09B a4edad05b) | Build mode: a new thing's pop not played; a model not on the lot drawn as a box until the next lot | the effect comes before the lot that has the thing: popped when that lot is made; a thing in hand's model file read in play, made with the lot's slots (a finish the lot lacks drawn plain in its colour until the next lot) | `rs-buildmode`, buy pictures |
| F12 | F | Mirrors: every resident counts as in the glass's view; the first `MAX_GLASSES` glasses only | `mirrors.rs` shortcuts | code; **fixed U-09A `6b2daaa56`**: view planes from the eye's image (`view_through`), every glass picked; unit test, game run |
| F13 | F | Cars whole: no doors, wheels, steering or tilt | `movers.rs` (accepted at P2 as a later package) | play; **fixed U-09A `29acbbc65`**: wheels turn/steer, body tilts, doors swing (policy::cars state, `door_matrix`); worker+main game runs, unit test; no ride, no contact shadows (left as shortcut); **U-10E**: a taxi pictured with its rear door open and its passenger in (`__cars` now gives the doors' bits, `bebc0c1f6`) |
| F14 | F fixed (U-10A cc196fff9) | Dev pages: identity labels, the clips' labels and buttons, the gallery labels and `scale=adult` residents not ported; framing of characters-close/feet/hands/heads/near/skins; the quilt's texture on poses-close (characters 1.96 / 5.1 to characters-feet 8.42; gallery-objects 7.91; clips 3.91; poses-close 1.55 / 5.4) | not the framing (blended pairs put heads, hands and feet on the same pixels): the RS drew the game's contact shading (AO) and the residents' contact blobs on the stage pages, the TS's `pcStage.ts` neither (halos round heads, dark seams between bodies read as "wider", rings round feet, a flatter quilt); labels, clip buttons and gallery residents not ported; gallery/clips default lists sorted (TS: manifest order); no half blink in the moods row. Now: `noao` and no blobs on stage pages, a kit label layer (`dev/labels.rs`), `scale=` residents, manifest order, `PartialFace::lid_u`. All 35 stage pages in (worst characters-identity 1.58 / 4.9, gallery-nature 1.46 / 2.7, poses-close 0.74 / 1.4) | dev pages ; **U-11C**: the clips page's buttons work (`1beb43db0`: clips run on the page's clock, Play/Pause, Rest, Open, All clips, a clip's button; same states as the TS in a click-through, both threads) and the pose bench's problems line is drawn on the page (`42dea9447`) |
| F15 | F | Paused still view draws 482 (Medium) / 511 (High) a frame in `render.mjs`'s mirror-still (target 0) | **fixed 2bfdcd850 (the measure; U-09C)**: the bench forced the frames (game at speed 1, the measurement marked the scene changed every refresh, no mirror in the village so the camera orbited). Paused and held: 2 frames drawn in 20 s, ~40 draws a second, client thread 7.4–8.6 ms a second (0.06–0.07 ms a refresh), both threads, village and `--scene mirror`; the client itself sleeps when nothing changes | vsync rows |
| F16 | F | Draw counts over the targets: Medium orbit 691 (target ≤ 160), wide 1,348 (≤ 220; TS 1,069) | partly fixed by U-10B (port/draws, notes/U-10B.md): 783 m 778 → 372, town view 1,241 → 420, wide 1,349 → 1,182, orbit 665 → 652; picture and GPU/CPU unchanged. Still open: what is left is distinct meshes (the lot's templates, near groups' models, partly seen groups' squares), one indirect draw each; below that needs cluster pulling in every surface shader. Draw count is not the GPU cost here | vsync rows |
| F17 | F | Low CPU 1.26–1.36 ms (target ≤ 1.0); worker CPU p99 5.4 ms Medium orbit (≤ 3; main thread 2.1) | **worker p99 fixed U-10D `ccfa59421`**: the slow frames came in both thread modes: the sound took the whole world in again on every world update (15–27 ms), the stream's ranks were worked out on the frame (5–9 ms); now only what changed, ranks lazily. 3 rounds A/B: Medium worker p99 6.13 → 2.85, main 2.46 → 2.28; pictures identical. **Low still open**: 1.29 → 1.04 worker (0.94–0.95 on a quiet machine), 1.27 → 1.15 main; the rest is per-resident pose work (~0.4 ms for 695) and the street's streaming units (5–15 ms single frames), notes/U-10D.md | vsync rows |
| F18 | F | 783 m High throughput: worker 10.7 ms a frame, main 10.4 (target ≤ 9) | U-09C: main thread's 157 ms stalls fixed (0a913f4b1: ≤ 4 frames in flight); still open: the GPU alone takes 8.9 ms a frame and the worker's frame is GPU + CPU (Chrome's one frame in flight for an OffscreenCanvas without vsync, notes/U-09C.md): needs less GPU work (F16). U-10C (notes/U-10C.md): still open, cause found: the main pass is the GPU's frame and ~5.7 of its ~8.6 ms do not shrink with the pixels: it draws 9.2 M triangles from 783 m (the street's full versions within 100 m of the target, the viewed lot's house 2.2 M, the flowers 1.0 M), the TS's LOD rules; reordering (cut-outs after the opaque draws, the town before the land) and the passes round it (shadows 0.1–0.2, present 0.1–0.3) win nothing; the eye's far-version rule past 400 m wins 0.7 ms but changes the picture (5,461 px over 8 at town-centre-783-day): owner's call | throughput rows |
| F19 | F fixed (U-10E 809f5d95b) | A missing file answered with `index.html` (200) panicked the client at `characters/data.rs:419` | every fetch path already refuses a status that is not 2xx (`fetch_response`, ML, voices); a page with status 200 in place of a binary was read past its end: the character set, a life stage and the close-up bodies now check every block against the file's length and fail with an error (TS: its typed arrays throw); unit test | `rs-creator --url` on a stale TS build |
| F20 | F fixed (U-10E 553314eb8) | Creator's game: the flat's ground floor (the Elm Bookshop below) a wooden floor with a cabinet on RS, a bare slab on the TS | the TS is right (`flatLids.ts` `closedParts`, `session.ts` `mayOpenNow(plot, false)`): the place under the household's flat may not be shown open, it keeps a plaster lid and nothing in it is drawn; the RS's `PlotView::closed` was a shortcut (`false`). Now the lot's closed parts are worked out with the session's rule, things, items and residents in them left out, the lids drawn (at the cut walls' stub, at the storey's top with the walls up), the ladder rebuilt when the set changes (`closedKey`) | `bench-results/u10e/creator-game-ts-before-after.png` ; **U-11C `95a30eeb4`**: the lamps in a closed part are left out too (TS `placeRoomLights` `inView`; the room keeps its fill as the TS), unit test |
| F21 | F fixed (U-10E afc50f458, tool) | `rs-home.mjs` on the TS production build timed out once on "Snug" | not reproduced in 3 runs (the TS's step 5 offered no garden size in them, T2); found: a choice not offered at that moment made `isEnabled` wait out Playwright's 30 s and end the run, and a click whose lot was not drawn again in 30 s ended it too: both now logged and not timed | `rs-home` |
| F22 | F fixed (U-10E 78fac59c7, tool) | `rs-fit` main thread failed once on "the speed key 2 moves" | a tool flake, not a client race: the HUD shows the speed of the simulation's last view (`game.speed = ui.speed`, as the TS), so a view sent before the key shows the old speed for a moment; the check read the button and the session apart within 4 s. Main thread: 30 of 30 presses shown in 55-131 ms. Now both read together within 10 s | `rs-fit` |
| L1 | F fixed (U-10F 2ea8302f6) | Built-land strokes moved less on the RS (0.44 vs 0.61 m raised, 1.7 vs 2.4 lowered) | not the land code: the scripted brush was held each frame's time and the TS dev page ran slow frames; held 1/60 s a point (`__land.stroke` `dt`): 0.44 / 1.66 m on both | `land.mjs` |
| L2 | F fixed (before U-10F) | One farm field drawn as grass where the TS has plowed rows | not seen any more (`17b`, `18` plowed on both, base build too) | `land.mjs` |
| L3 | F fixed (U-10F 2e1bce37b, fcd6ba704) | The game's grass not grounded again after land strokes | regrounded (at the datum) and recoloured after each stroke; grass vs land after the built strokes −0.874 / −0.25 m on both clients | `land.mjs` `__groundDrawn` |
| L4 | F fixed (U-10F ac144a932) | The land settler made on the town surveyed when the Land tab opened: stale once the town was laid with other roads | the settler follows the town laid now; after a bridge the raise is `settled surface taken` (base: `solved`) | `land.mjs` on `c6i15w` |
| L5 | F fixed (U-10F 0dadc16bf, 8d866ab55) | `land.mjs` pairs: the camera turned while a land stroke was dragged in play (`15b` 38.8 mean); `__camera` poses were turned back home by the director (`13`, `14`) | the left-drag orbit stops while a brush is down, as the TS's; `__camera` takes the camera back (TS `placeCamera`); now 3.4–7.6 mean, the RS's level on these views | `land.mjs` pairs |
| L6 | F fixed (U-11B 950c7a0a6) | `land.mjs` step 2–3 pairs (`10-step2` 17, `10-step3` 41, `11-step3` 39 mean): the RS reframes to the town's overview in step 3, the TS keeps the player's zoom | three causes: the RS's land stage and town stage are two rigs (the TS's one `menuScene` rig keeps its offsets): the town's now takes the land's pose and the player's moves while the land is up and as the town comes up (`OverviewCamera::take_player`); at a step's change the TS's old `TownStage` lets go of its nearest claim (`OVERVIEW_NEAREST`, 50 m) before the new one claims `OVERVIEW_CLOSE`, so a zoom nearer than 50 m is pulled out to 50 m (steps 4–5 claim 50 m): the RS now sets each step's nearest the same way; the land's rig framed over a flat 0 (the TS's over the landscape's `heightAt`). Now `10-step2` 3.05, `11-step3` 6.94 (front paths and lamps differ: content), `10-step3` 5.93 mean against a fresh TS run. Back from step 3 to step 2 still showed step 2's old view (U-12 item 2): fixed U-13 59695ad53, the land takes the town's camera as it comes back up (step 2 after Back vs step 3 moved: TS 10.4, RS 12.1 worker and main; was 27.8) | `land.mjs` pairs, `bench-results/u13/back-ts-rs.png` |
| L7 | F fixed (U-11B 55fa8ad4e, tool; no client change) | Step 1's mound with the same points and held time: 4.92 m TS, 4.76–4.9 RS (in play 3.51 on both) | not a client difference: the brush is the same to the cm (`land.mjs` now logs the land before and the middle after each stroke: 1.78 m, then +1.64 / 3.28 / 4.92 / 4.92 / 4.92 on the TS and the RS worker and main thread, rose 4.92 on all three). The earlier spread was on both clients (TS 4.76–4.88, RS 4.68–4.92 in the logs since P4) between runs whose land before the mound was not logged | `land.mjs` |
| L8 | F fixed (U-11B f89329499) | The land's haze curtain not uploaded again after a land stroke moved the lot's datum (U-08A) | `LandHaze::upload` uploaded only a newly made curtain; it now keeps the datum it was uploaded under and uploads again when it moves | code, `land.mjs` |
| L9 | F fixed (U-11B 7a5ceff85) | The ground tiles' bounding spheres kept the old datum (U-08A) | worse than that: the sphere had the datum added in the mesh's space and the instance lowered it again (the datum counted twice); now in the mesh's own space, the instance's lift on a datum moved carries it | code, `land.mjs` |
| T1 | T | Back in step 2 after edits: TS shows 61 roads and 0 edits (it drops the edits); RS keeps 60 roads and 3 edits | TS's fault | edit session |
| T2 | T | Step 5's home list: TS lacks Snug/Roomy rows | TS's fault | `rs-home` |
| T3 | T | TS creator, first run: "step 5 opens with a home chosen … null" (the rerun passed) | TS's flake | creator-dev |
| F23 | F fixed (U-11D ba01bbb6c) | Scroll thumbs shown at rest | Chrome's overlay bars show only while scrolling: now 1 s after a scroll, faded | step 5 pairs |
| A1 | A owner | Medium GPU 4.2–4.4 ms against the 2.4–2.6 budget (TS 5.1) | owner 2026-12-02: keep the TS's look | vsync rows |
| A2 | A owner | Town paving drawn by RS where the TS menus have none (town-day Medium 3.17 / 8.6, High 3.09 / 8.2, Low 4.78 / 14.5; s36 town-day) | owner decision (uncopied menu paving) | render, s36 | **fixed U-11D `d036e8f49`**: laid flat as the TS's overview; Medium 1.97 / 6.7, High 1.90 / 6.3, Low 3.44 / 13.3 (trees, small things left)
| A3 | A owner | Step 5 keeps the drive and front path | owner decision | p45 pairs (4.0–5.7) | **fixed U-11D `d036e8f49`**: no drive/path on the chosen lot; step5 3.13, step4 3.80 (framing, garden furniture left)
| A4 | A owner, **fixed U-11A 0825ec312, 7e68f3d2e** | Editor 0.05–0.15 s slower in places (here town shown: swap a park 0.82–0.87 against 0.69 s, undo 0.95–0.98 against 0.90, clear a street 0.98–1.07 against 0.97; every other edit faster) | the stage waited for the town worker's assemble and the game's `World::new` before laying the edited town; now it shows the settled draft (the settle's preview spliced into the game's town on screen, only the lots the edit changed laid from it) while the game starts behind it, and the street stands on the ground's surface (one solve). Edit session, release bench builds, 3 rounds alternated, TS dev each round (notes/U-11A.md): all 14 edits at or ahead of the TS in both thread modes, town shown and built again (swap a park 0.43 / 0.40 s against 0.70, undo 0.48 / 0.50 against 0.89, clear a street 0.63 / 0.60 against 0.98, remove a lot 0.55 / 0.52 against 1.20); the settled pictures paired before/after unchanged | edit session |
| A5 | A owner | `leanTargets` unused (rg11b10 everywhere) | owner 2026-11-29 | code |
| A6 | A tool | `ts-fit` does not set the camera's alpha as `rs-fit` does: fit pairs 12–46 mean | tool | fit pairs |
| A7 | A tool | Live clock, residents and dice differ between the two runs: storeys (3.7–4.1 mean), create making/other dice, creator game shot (21 mean: other resident), previews-stage glance phase (4.0–4.3) | tool | those pairs | **creator household fixed U-11D `b95fed470`** (tool edited another member); creator game shot still 33 (camera, tooltip; not found)
| A8 | A tool | Narrow (740) panes scrolled apart; step 5 stream hook not on a `--url` build; step 3 "centre" pose not set on RS (no stream hook) | tool | create, p45 |
| A9 | A tool | `rs-graphics`'s "switched = fresh" picture taken with another floor shown (Floor 1 / Ground): draws 354 / 295 | tool (the check holds no floor) | rs-graphics |
| A10 | A tool | TS `mirror-still` fails "No mirror in the scene" (as in the before set) | tool (village scene) | vsync rows |
| A11 | A tool | RS's sim wasm, VRAM and wasm memories not read by `gameplay.mjs` (3.5 MB "VRAM" is only the JS-side textures) | tool: the census reads the TS's | memory row |
| A12 | A tool | `tools/wasm-cache.sh` reads `target/` and not `CARGO_TARGET_DIR`: a cold build with another target dir fails at `sw` (the cold time was taken with `target/` set aside) | tool | cold site build |


## 5. Not run

- Safari and Firefox: not run (no WebGPU driver for them here). Hard reload outside Chromium: not run.
- The M1: unreachable (ssh refused), so no M1 numbers; the cold Pages build time is this Mac's.
- Cold pipeline warm-up with the GPU shader cache cleared: not measured (Chromium keeps its cache in the profile; the
  tools start a fresh profile, so "first frame" below is a cold-profile boot, not a cleared driver cache).
- Language model, speech and voice rows: not re-run (ML packages unchanged since GATE-3's numbers).
- `steps.mjs` hashes: RS and TS are different clients, so the hashes are only checked stable per client.
