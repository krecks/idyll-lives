# GATE-2: own interface, good enough and small enough?

U-01's spike, measured 2026-11-28 on the M3 Pro (18-core GPU, macOS 27.2), Chromium 1248 headless on the real GPU
through Playwright 1.64.1 (`--enable-webgpu-developer-features`: full-precision timestamps), the Rust client served by
the Vite dev server of the `m0/ui` worktree. Release wasm (fat LTO, native `wasm-opt -O3`), never the dev profile.
Branch `m0/ui` with `feat/render-rs` at 79a059ada merged in. Tool: `bun tools/bench/rs-ui.mjs` (the client answers
through `?probe=ui`). The machine was shared with other packages' builds and benches during every run (load average 9
to 20): times are given as the least and the median of six runs, and the least is the one to read.

## The table (RUST-PLAN.md 8.2)

| Measure | Result | Holds? |
|---|---|---|
| Text at 11 to 13 px beside Chrome's | Same face, eight samples (11, 11.5, 12, 12.5, 13 px at weight 500; 12 px at 550, 650, 750), pixel ratio 1 and 2: the same width to the pixel (one of 16 rows 1 px of 470 off), the same baseline in all 16, 0.6 to 1.8 % more ink, 2.1 to 5.4 % of the ink not where Chrome's is. Screenshots: `gate-2/text-1x.png`, `gate-2/text-2x.png` (ours left, Chrome's right). | **Yes** |
| Typing with an IME | A composition made through DevTools (`Input.imeSetComposition`, `Input.insertText`) starts in the real field, its unfinished text reaches the client, the commit too, in both thread modes. A real system IME with its candidate window was **not run** (it needs a person at a headed browser). The committed text (日本) is outside the shipped face: see "Found on the way". | **Yes, as far as a tool can type** |
| Playwright `getByRole` click, `fill`, `.value`, a range by arrow keys | 24 checks a thread mode (worker, main thread), all 48 pass, 4 runs on the dev profile and 4 on release. | **Yes** |
| wasm size of text + layout | `client.wasm` grows by **2.09 MB raw, 786 KB gzip, 573 KB brotli** (about three quarters text, a tenth layout). With the text and layout crates at `opt-level = "s"`: 71 KB gzip less. The font: 563 KB raw, **303 KB gzip**. | **Owner's call**: 26 % of the client's 3.0 MB gzip budget |
| Pass 14 under 0.3 ms at 2160p, pixel ratio 2, with glass | **0.38 ms at least (0.71 median)** for the spike's one glass panel, **0.56 ms at least (0.77 median)** for a busy HUD's worth (8 more glass panels, 3,480 quads). Pass 14 with no interface at all is 0.31 ms at least (0.36 median) there, and a cleared canvas alone 0.36 ms. At 1920 × 1080: 0.11 to 0.20 ms and 0.13 to 0.30 ms. | **No** at 2160p, ratio 2; yes at 1080p |

Three of five hold, one is the owner's to weigh, one does not hold as written. The last one fails on the canvas, not
on the interface: no full-canvas pass of 8.3 million pixels came out under 0.3 ms on this GPU, with or without quads.

## How each number was taken

### Text

`?probe=ui&plain=1` draws the eight samples ("Hamburgefonstiv 0123456789 Żółć Жд Ωλ") in `#1c2430` on plain white;
the tool puts Chrome's own lines 400 px to the right at the same tops, in the same file through the shell's
`@font-face`, `font: <weight> <size>px/1.4 'Inter Variable'`, `-webkit-font-smoothing: antialiased` (today's
setting). One screenshot holds both. For each sample the coverage a pixel is read back (dark on light), ours is laid
over Chrome's at every offset up to 3 px, and the best is reported: ink ratio (sum of coverage, ours / Chrome's),
the ink's width, the offset, and the share of ink that is not where the other's is.

| | Ratio 1 | Ratio 2 |
|---|---|---|
| Ink, ours / Chrome's | 1.015 to 1.018 | 1.006 to 1.011 |
| Width of the ink | equal in all 8 (224 to 265 px) | equal in 7; 469 against 470 px at 11.5 px |
| Offset (right, down) | 0, 0 in all 8 | 0, 0 in all 8 |
| Ink not where Chrome's is | 2.1 to 5.4 % | 2.2 to 4.5 % |

What made it match: glyphs unhinted (`DISABLE_HINTING`), placed at quarter pixels along the line and whole pixels
down, blended in the canvas' own gamma space as the browser blends, and the baseline put where Chrome puts it on a
Mac (ascent and descent rounded to whole CSS pixels, the lower half of the rest of the line above them). Before that
rule the baseline was 1 px low at 11 and 12 px. Weights 550, 650 and 750 are their own cuts of the variable axis
(`cargo test -p client-ui`).

Limits: one platform (Chrome on macOS; on Windows and Linux Chrome lays out in device pixels and rounds otherwise),
sizes up to 13 px (above 14 px Chrome moves the optical-size axis and cosmic-text sets only the weight axis), dark on
light only, no ellipsis, no italic.

### Typing, the mirror, Playwright

The shell keeps one transparent element a widget over the canvas (`client-shell/src/mirror.rs`): a `<button>`, a real
`<input type="text">`, a real `<input type="range">`, a live region. `rs-ui.mjs` on a 1280 × 720 page, per thread
mode:

| Check | How it is met |
|---|---|
| `getByRole('button', { name: 'Count' }).click()` | Playwright finds the element, checks it takes the pointer, clicks its centre; the shell sends the press on by its coordinates; the client's own hit test counts it. The live region says "Pressed 1 times" within a mirror tick (100 ms). |
| A keyboard click | Focus on the button, Enter: the browser's `click` with no pointer behind it goes to the client as "activate node". |
| `getByRole('textbox', { name: 'Street name' }).fill('Bench Street')`, `.value` | The value reaches the client; `document.querySelector('#mirror input[type=text]').value` reads it back; while the field has the focus it shows the text itself and the client does not draw it. |
| Typing | `keyboard.type(' 12')` after End: "Bench Street 12". |
| The hand-over | The same words drawn by the browser (focused) and by the client (not): the same place to the pixel, the same ink width (91 px), 2.4 % more ink, 3.3 % of it not where the browser's is. Pictures: `gate-2/field-focused-*.png`, `gate-2/field-drawn-*.png`. |
| A composition | `Input.imeSetComposition('にほん')`: `compositionstart` reaches the client and its value is "Bench Street 12にほん"; `Input.insertText('日本')`: composition over, "Bench Street 12日本"; the field holds what the client holds. |
| The range | Focus, ArrowRight three times: 40 → 43 in the client and in `.value`; Home 0, End 100. A press at a quarter of the track: 25 (the client moves it, the element follows); a drag to three quarters that leaves the box: 75. |
| F3 | The overlay shows fps, frame and CPU ms, GPU ms with the passes ("(coarse)" when timestamps are rounded), the picture's size, draws, passes, writes, held refreshes, the interface's quads and its layout and paint times. Picture: `gate-2/spike-worker.png`. |
| The hold gate with an interface | Still: 0 submits, 0 canvas textures, 0 frame requests in 1 s. A hover on the button: exactly 1 submit, 1 pass (pass 14), 2 draws. |
| The console | No WebGPU message, no page error. |

Also still passing with the mirror in the shell and the spike in the loop: `rs-threads.mjs` 100/100, `rs-device.mjs`
107/107, `rs-hooks.mjs`.

### Size

`client_bg.wasm` after wasm-bindgen and `wasm-opt`, built with `--features bench` (the spike is behind it; a release
build without `bench` links none of the interface yet).

| | raw | gzip -9 | brotli -q 11 |
|---|---|---|---|
| `feat/render-rs` 79a059ada | 2,032,441 | 478,187 | 350,763 |
| the same with the interface (this branch) | 4,121,777 | 1,264,630 | 924,242 |
| **the interface** | **+2,089,336** | **+786,443** | **+573,479** |
| text and layout crates at `opt-level = "s"` instead of 3 (measured before the merge: 2,443,209 → 2,229,282 raw) | −213,927 | −71,191 | −51,334 |
| `client_shell_bg.wasm` (budget 80 KB gzip) | 144,644 | 56,753 | 47,599 |
| of which the mirror and the text field (before the merge: 135,871 raw against A-02's 112.1 KB) | +23.8 KB | +8.9 KB | - |
| The font, `assets/fonts/Inter.ttf` | 563,104 | 302,978 | 248,366 |

Where the interface's bytes are, by crate, in the module before `wasm-opt` (`twiggy top`; code only):

| Crates | KB | |
|---|---|---|
| skrifa + read-fonts (font tables) | 717.6 | **two versions of each are linked**: cosmic-text and harfrust use skrifa 0.40 / read-fonts 0.37, swash uses skrifa 0.44 / read-fonts 0.41 |
| harfrust (shaping) | 298.0 | |
| taffy (layout) | 243.6 | all default features on (block, float, calc, content size, grid, flex) |
| swash + zeno (rasteriser) | 223.1 | |
| cosmic-text | 87.5 | |
| Unicode tables' code, fontdb, ttf-parser | 36.5 | |
| client-ui itself (text, layout, paint, mirror model) | 18.9 | |
| data segments (Unicode tables) | +310 | 700.9 → 1,010.7 |
| std generics made for these | +247 | 738.4 → 985.6 |

So text is about three quarters of the 786 KB gzip, layout about a tenth (shares of the unoptimised module, not
measured apart after `wasm-opt`). The plan's `opt-level = "s"` for `client-ui` reaches 19 KB of this: the bytes are in
its dependencies. Setting them to `"s"` (nine `[profile.release.package.*]` entries: cosmic-text, harfrust, skrifa,
read-fonts, swash, zeno, taffy, fontdb, ttf-parser) was measured and **not committed** (the root `Cargo.toml` is not
U-01's): 71 KB gzip less, paint 0.28 → 0.33 ms a frame at 3,480 quads, the first show unchanged.

Levers not measured: one version of skrifa and read-fonts (an estimate from the table: 300 KB raw); taffy with flex
and grid only; shaping with swash's own shaper instead of harfrust and cosmic-text (the covered scripts need no bidi
and no complex shaping: an estimate of half of text's bytes, and our own line breaking).

**The font.** Inter 4.1's variable TTF (weight and optical-size axes) cut with `pyftsubset` to the seven Unicode
ranges `@fontsource-variable/inter` ships today (latin, latin-ext, vietnamese, cyrillic, cyrillic-ext, greek,
greek-ext: 1,681 code points, 1,869 glyphs) and to the layout features in use (kerning, marks, contextual forms,
localised forms, tabular numerals, case forms; the stylistic sets and character variants are dropped). 57 % of the
file is the variation data (`gvar`, 322 KB). Today a player downloads the latin subset alone (72,920 B woff2) and the
others when a page uses them (340,256 B for all seven); the one TTF is 303 KB gzip for everyone. A latin-only cut of
the same TTF is 151,680 B raw, 80,957 B gzip: two files (latin at start, the rest when first needed) would bring the
first download to today's. Italic: 8 uses today, all small hints; no italic face is shipped (it would be about as
large again); cosmic-text can slant a glyph by 14° (not wired).

### Pass 14

A 1920 × 1080 page at pixel ratio 2: a 3840 × 2160 canvas. The kept picture is a stand-in (an HDR `rgba16float`
texture at the resolution setting's 1920 × 1080, drawn by a shader), composed and scaled to the canvas by pass 14's
first draw with a stand-in for R-10's maths (exposure, vignette, ACES, gamma, contrast), then the interface's quads
in one instanced draw; glass reads a quarter-size copy (480 × 270, composed, blurred by 20 CSS px in two passes) made
on scene frames only. Key I runs 120 interface-only frames (one label changes each frame); the renderer's timing
averages the last 60 by pass-level timestamps (`Passes`, not coarse). Six runs a row.

| What pass 14 draws (3840 × 2160) | Quads | GPU ms: least / median / most | Client thread ms a frame |
|---|---|---|---|
| A cleared canvas alone, no pass 14 (R-01's probe) | - | 0.357 (one run of 3 × 60 frames) | 0.13 |
| The picture, no interface | 0 | 0.314 / 0.361 / 0.551 | 0.25 |
| The picture copied instead of composed, no interface | 0 | 0.337 / 0.420 / 0.591 | 0.33 |
| The spike's panel (glass, 300 glyphs, a button, a field, a range) | 337 | **0.377 / 0.708 / 2.445** | 0.27 |
| + 8 panels of text, plain white instead of glass | 3,480 | 0.383 / 1.010 / 1.010 | 0.60 |
| + 8 glass panels of text (a busy HUD's worth: a third of the screen) | 3,480 | **0.556 / 0.769 / 1.368** | 0.59 |
| + 16 glass panels | 6,629 | 0.560 / 0.893 / 2.043 | 0.91 |
| Main-thread mode: the spike's panel / + 8 / + 16 glass panels | 337 / 3,480 / 6,629 | 0.354 / 0.506 / 0.708; 0.600 / 0.801 / 1.030; 0.576 / 0.997 / 1.072 | 0.27 / 0.76 / 0.99 |

| The same at 1920 × 1080 (pixel ratio 1) | Quads | GPU ms: least / median / most | Client thread ms |
|---|---|---|---|
| The picture, no interface | 0 | 0.155 / 0.166 / 0.207 | 0.28 |
| The spike's panel | 336 | 0.111 / 0.201 / 0.202 | 0.29 |
| + 8 glass panels | 3,415 | 0.134 / 0.298 / 1.805 | 0.61 |

What the rows say:

- **The floor.** Pass 14 without any interface is 0.31 to 0.36 ms at 3840 × 2160, and so is a canvas that is only
  cleared. Copying the picture instead of composing it is no cheaper (0.34 to 0.42 ms): the cost is 8.3 million
  pixels written, not the compose maths. No pass 14 can be under 0.3 ms at this size on this GPU.
- **The interface's own share** over that floor: about 0.06 ms for the spike's panel and 0.24 ms for 8 or 16 glass
  panels by the least values; 0.35 to 0.53 ms by the medians. Glass against plain white: about 0.17 ms more for 8
  panels by the least values.
- **The spread.** The same work comes out in two groups 2 to 3 times apart (8 glass panels: 0.56 and 1.37 ms;
  8 plain: 0.38 and 1.01 ms), within one page and between runs. Other processes used the GPU during the runs, and an
  interface-only frame leaves the GPU nearly idle, which may let it clock down. Not resolved: on a quiet machine the
  rows should be taken again, with the scene drawing too.
- **Scene frames** (stand-in picture + the glass copy's three passes + pass 14): 1.0 to 2.0 ms of GPU time a frame.
  The glass copy's own cost is not known: its passes read 0.03 to 0.31 ms each and do not add up to the frame (pass
  times overlap on Apple GPUs), and the spike has no switch that leaves the copy out.
- **CPU.** An interface-only frame costs the client thread 0.25 to 0.33 ms with the spike's panel (layout 0.10,
  paint 0.04, mirror 0.005, the rest the loop and the renderer's frame), 0.59 ms at 3,480 quads (paint 0.28) and
  0.91 ms at 6,629 (paint 0.51): the spike builds the whole quad list again on every change and uploads it whole
  (278 KB at 3,480 quads). Worker and main thread are the same within the noise.
- **The first show** is a hitch: the first frame lays out in 11 to 12 ms and rasterises its 313 glyphs in 7.6 to
  8.1 ms (25 µs a glyph), in code the browser has not optimised yet; with 8 more panels 17 to 23 ms + 9 ms (420
  glyphs). The plan's answer (Latin-1 rasterised at load, at most 32 new glyphs a frame) is not in the spike.

## Found on the way

- **Text outside the face.** A name typed in a script the face does not cover (Chinese, Japanese, Korean, Arabic,
  Hebrew, Thai, emoji) shows in the focused field (the browser falls back to system fonts) and as missing-glyph boxes
  once the interface draws it. Today the browser falls back everywhere. wasm cannot read system fonts. Ways out:
  draw such strings through an `OffscreenCanvas` 2D `fillText` into a texture (the browser's fonts, in the worker);
  ship more faces on demand; or refuse such characters in names. None is built.
- **One face for everyone** is 303 KB gzip where today's first download is 73 KB (above).
- **Value echoes.** A form element's value must only be set by the client when the client itself changed it:
  telling the whole node back after a focus change cleared a field that `fill` had just filled (main-thread mode).
  The mirror's ops carry "keep the value you hold" for every other change (`client_ui::a11y`).
- **Space on a focused mirror button** is the game's key (the shell prevents its default), so only Enter clicks it.
  The focus model (U-02) has to say which wins.
- **The loading screen's `#boot`** has `role="status"` too: `getByRole('status')` finds two elements until U-06
  removes it.

## Not measured

- A real system IME (candidate window, dead keys on a real keyboard), a phone's keyboard, a screen reader.
- Safari and Firefox (as A-02 and R-01).
- Pass 14 over a real scene (R-05, R-10): the picture is a stand-in, and so is the compose maths.
- The interface with real screens: scrolling, clipping, icons, images, paths, animations, container queries
  (U-02 and the screens).
- The font on GitHub Pages. On the dev server it is asked for twice (the client's fetch for the atlas, the page's
  `@font-face` when the text field is first shown) and downloaded once: the second answer comes from the HTTP cache.

## How to take it again

```
cargo client-loader --bench                  # the release profile
PLAYWRIGHT=<path to playwright/index.mjs> bun tools/bench/rs-ui.mjs --port <dev server's> --json gate-2.json
cargo test -p client-ui
```

## Owner decision (2026-11-28)

Accepted. The own interface stays (no DOM fallback, OD-2 closed). Its size is accepted. The 2160p target becomes: pass 14 at most 0.2 ms over the same pass with no interface (the empty full-canvas pass alone is 0.31 ms on the M3 Pro).
