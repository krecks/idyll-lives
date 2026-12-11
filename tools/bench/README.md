# Browser benches

The Rust client has a rendering benchmark built in: open a bench build's `/?bench=<scene>` (`crates/client/app/src/bench`). `cargo webbench <what>` (`crates/bench`) runs it and the game itself in Chromium on the real GPU, driven over the DevTools protocol, and writes what it measured to `bench-results/`.

| Command | Does |
|---|---|
| `cargo webbench render` | Starts `cargo serve` (or uses `--url`), opens `?bench=` at 1920×1080 and device pixel ratio 1, once per preset × scenario × CPU slow-down × diagnostic, and writes `results.json` and a markdown table to `bench-results/<time>/` (medians with `--runs`). `--shots <dir>` takes reference screenshots of 9 fixed poses (named ones beside them, `--poses`: `down-day` is `play-day` with every wall down), `--pages` the dev pages' (held still: the gallery, clips, residents, poses and previews, below); `--compare <dirA> <dirB>` counts the pixels that differ (`cargo shots compare`). `--looks <dir>` shoots the pages (and `--poses`) once in the soft look and once in classic PBR and tiles each pair into one sheet (`<dir>/pairs`); any two shot folders tile the same way with `cargo shots sheet --name before --name after <dirA> <dirB> --out <dir>`. `--shots <dir> --poses play --presets medium,low` shoots the play set (the home lot from the play camera by day with the sun behind and ahead, at dusk and by night, the same with the walls up, from 80 m, from across its street, and the menus' town), the pictures a change to the look is judged by; `--poses day` the day set (the play camera over three homes of the scene in the morning, at midday and in the late afternoon, and the home with its walls up); `--poses close` the close set (zoomed all the way in, 6 m, over the home from two sides by day, at dusk and by night, over a fuller house, and the garden by night from 12 m; the pages `gallery-soft`, `gallery-drape`, `gallery-wood`, `gallery-plain`, `gallery-shrubs`, `gallery-conifers` and `previews-catalogue` are the same kinds of thing on their own and as Buy mode pictures them); `--poses ref`, `sky`, `water` the reference, sky and lake sets. `cargo shots stats <dirA> [<dirB>]` (crates/tools/src/shots.rs) measures shot folders (brightness percentiles, clipping, saturation, how much of the frame is one tone, contrast at four sizes), and `cargo shots steady <dirA> <dirB>` how much pictures change when the camera moves a quarter of a pixel (`--extra 'tx=0.004&tz=0.004'`), which is what shimmers in play. `--mirror-scene` writes the mirror bench's scene (the village save with the home's living-room grandfather clock turned into a standing mirror, `web/public/bench/mirror.json.gz`, not committed: delete it when done; then `--poses mirror-day-0,mirror-day-15,mirror-night-0 --extra diag=freeze --scene mirror`). `--jobs <file.json>` runs a list of command lines in one invocation (see below). |
| `cargo webbench gameplay` | The end-to-end gameplay baseline: from process start (its own `cargo serve`, `--port 5222`, or `--url`) it launches Chromium on the Rust client (`/`, a `cargo client-loader --dev --bench` build), goes boot → Load game → the village bench save imported → Continue, then plays at 1× for `--secs` (default 150) and shuts down cleanly. Every second it records CDP `Performance.getMetrics` deltas (main-thread task/script/layout busy %), the browser process tree's RSS, CPU % and GPU-process CPU % (`ps`), the page's JS heap and DOM nodes, every worker's own JS heap (each worker attached on a second DevTools connection, nested ones too, as it starts: `workersSeen`), and the client's own `stats()` (`window.__gameStats()`: GPU ms, draw calls, frame ms); every animation frame's gap is kept raw. CDP network events give every request's bytes, cache and timing, and the resource timing entries the asset bytes per stage. At fixed seconds of play (`--reads 30,70,110,140`) it makes a collected read: the game paused, the page's heap collected and a critical memory-pressure notification sent, then the renderer's and the GPU process's `phys_footprint`, a memory-infra dump of their allocators, the workers' heaps (collected with the page's), the sim's WASM (`__gameStats().simMemoryBytes`: the sim worker's own report), the renderer's census (`__memCensus`) and the world's plots, households (`__world()`), residents and objects; the game plays on after, and the read's time is left out of the window. Writes `raw.jsonl`, `summary.json` (with each key's median and spread over the reads, `memory.collected`) and `report.md` (stage timeline, per-metric min/mean/median/p95/p99/max, memory over time, the workers as they started and their heaps, the page's canvases, network/disk, run 1 vs run 2 stability) to `bench-results/gameplay-<time>/`. A stage timeout, a page error or a short steady window fails the run with a non-zero exit. Every sample also has `frameAllocs` (the allocations a drawn frame made over the second, from `__gameStats().frameAllocs`' running mean and count) and `frameAllocsMost` (the most one frame made since the client started). `--soak` is the 30-minute memory soak: one run of `--secs 1800` with reads at 60, 600, 1200 and 1740 s (flags given win: `--soak --secs 150 --reads 30,140` is a smoke run). |
| `cargo webbench profile` | Profiles the **real game** instead of the bench scene: opens the Rust client's `/?lot=1&state=<name>&quality=<preset>` (a `cargo client-loader --dev --bench` build, WebGPU; `cargo assets`' output served as `?opt=`), presses `--speed`, records its own animation-frame gaps for `--secs`, then reads `window.__perfReport()`; meanwhile it samples `window.__threads()` once a second for the sim worker's second (its steps split into the ticks and what went to the client after them, the lot meshes of that, the JSON bytes said, and the client's time reading them). Writes `frames.json`, `perf.json`, `threads.json` and `report.md` (frames a second at the gap p50/p95/p99/worst, counts under 50/30/20/10 fps, a `Sim` line of those samples, dropped frames and long tasks by phase, worst frames, slowest spans) to `bench-results/profile-<time>/`. |
| `cargo webbench loading` | Times what a player waits for on the Rust client (`/`, a bench build), in a new browser context per run: by default a visit that Continues a save (the page to the main menu, Continue to the game up); `--newgame` goes through New game's five steps as a player does (step 1's land made, "Lay out the streets", "Build the town", step 4's portraits, step 5's Move in to the game up), its dice seeded from `--seed` by `?random=` (the same world in every run and every build measured; `--world <place> --options …` or `--code <world code>` for another). `--again` opens the page a second time in the same context; `--back` then goes back to the menu and in again. Medians of `--runs` to `bench-results/loading-<time>/report.md`, and each visit to `run<n>-<first|again>.json`: its moments (ms), `marks` (the page's clock at each), `query` (the world's flags as the URL had them), `seed` and `report` (`entries`: the page's spans, `--newgame`; `marks`). A visit has 15 minutes (its waits' own limits inside), its new context and page 2 minutes: past them the run fails and is tried again (twice at most), never hangs. `--thread main`: the client on the page's main thread. |
| `cargo webbench check` | The pictures an object task needs (`play`, `places`, `sheet`): "Checking things in the browser" below. |
| `cargo webbench voices` | Residents' speech end to end (a bench build; the voice model under `web/public/voice`: `cargo fetch-voice`): Resident voices and Subtitles switched on in Settings over the village save Continued, the speech loaded, one of the household walked onto the lawn (`__controls.walkTo`), the camera on them, a line said (`__voices.say`): the clip on the voices' bus (`__osw.mix().speaking`), their mouth through the line's shapes (`__gameStats().session.voices.mouths`/`segments`), the line in their speech bubble (`overlays.bubbleTexts`), the bubble gone when it ends. `--thread main`, `--headed`, `--port 5560`/`--url`, `--out`. |
| `cargo webbench site` | A `cargo site --bench` build as Pages serves it: only what `web/.site` holds, under `/idyll-lives/` as on Pages, by a static server of its own (no isolation headers, no dev endpoints) that notes what it could not answer (a file asked for outside `/idyll-lives/` is missing). `/idyll-lives/?lot=1` plays the village; fails when the client asks for a file the site lacks, no residents' body (`characters/*.bin`, compressed on a site) came, the console says "did not load" or a panic, or the title's `residents.drawn` stays 0. `--site web/.site`, `--secs 40`, `--headed`, `--out`. |
| `cargo webbench persist` | What the game keeps in the browser, in both thread modes (`--threads worker,main`): the village imported, two settings and a tag filter stored with a key of each a later build would add; Continue, the game plays, saved into a new slot (`__osw.save`) and the autosave (`__osw.autosave`), the home kept as a blueprint (Build mode's "Save this house"), two settings changed in Settings and a tag filter in the town view, the save exported from Load game (the file downloaded); the later keys kept, a reloaded page shows the changes. Then two tabs: an older version's tab holding the saves blocks them with the game's words in Load game; a newer version's is let through (the game's connection lets go) and the game's next call (an export) fails alike in each thread mode. `--headed`, `--port 5461`/`--url`, `--out`. |
| `cargo webbench land` | The land brushes end to end (`__land`, below): New game's step 1 shaped (a plateau, a pond on it, a river down to the nearest water, woods and a strip cleared, a peak, the brush's 120 m raise, smooth and lake and a 1 m raise that changes one sample per grid point it crosses), each stroke's frame times and pictures before and after; the streets, the town, a household, Move in: the pond is water to the simulation; Build mode's Land tab: a mound by the home paid, undone (paid back) and redone, water across a road bridged, undone and redone; saved, reloaded and Continued with the land as it was. `land.json` holds the frame times. `--seed 7`, `--thread main`, `--headed`, `--port 5186`/`--url`, `--out`. |
| `tiers.sh` | The sim's speed on the three city worlds at each fill tier over a game day: the big-world benchmark (`crates/sim-core/tests/big_world.rs`) built per label (or a binary given), best of `ROUNDS`, and a table to `bench-results/tiers/`. Each log also has the steps' instructions retired (`step instructions`: total, median, p99, p99.9, max; macOS), the measure to compare builds by: two runs at once on a loaded machine agreed to 0.001 % where their worst step's time differed by 28 %. |

They need a bench build first (`cargo client-loader --dev --bench`; `--prod [dir]` for `render` and `gameplay`: a `cargo site --bench` build, `web/.site` by default, served by `cargo serve --dir`) and `cargo assets`' output (`web/.assets/out`), which they serve on another origin as `?opt=`. Chromium is `CHROME=<executable>` when set, else Playwright's newest Chrome for Testing (`~/Library/Caches/ms-playwright/chromium-*`), else an installed Chrome: not `chrome-headless-shell`, which draws in software. Measurements run in a window, so their timing is the real display's. Shots, which time nothing, run headless: no window takes the focus, and it's still the real GPU. `--headless` and `--headed` choose for either. A window's shots come out about 2 of 255 brighter than headless ones (the screen's colour profile), so compare shots taken the same way: two headless runs of the same build differ in at most 0.12 % of their pixels. All play the game at 1 % volume. Chromium runs without the field trials Chrome for Testing turns on by itself (`--disable-field-trial-config`, as Playwright launched it): one of them (drawn by some fresh profiles, not all) halves the page's own frame rate every second or two once the page has drawn nothing of its own for a while (the game draws in its worker), so the page's `requestAnimationFrame` gaps went 60, 30, 15 frames a second headless and 120, 60, 30 in a window while the game drew on unchanged. Ctrl-C or SIGTERM closes the browser and the server the bench started and removes its fresh profile.

**The town view** (the play camera zoomed out past 120 m, to 900 m). `cargo webbench render --shots <dir> --poses town` shoots it over the main town's centre and over the home from 150 m (just into the town view), 400 m (the full town view) and 900 m (as far out as it goes), at 13 h, at dusk (19.5 h) and at 23 h: 18 pictures, `town-<centre|home>-<150|400|900>-<day|dusk|night>`, each `cam=over&over=…&radius=…&hour=…`. They are the game as a player has it there: a Big town with its residents going about that hour, a household of the player's, and the interface with the town tags (`hud=game`: the game's interface without the benchmark's summary). Each is taken in a scene saved at its hour, `town-day`, `town-dusk` and `town-night`, which are not in git (half a megabyte each, and they age with the save format); make them once, and again after a change to the simulation or the generator:

```sh
cargo state --scene --world country --options town=village --seed 7 --home town --hour 13 --name town-day --bench
cargo state --scene --world country --options town=village --seed 7 --home town --hour 19.5 --name town-dusk --bench
cargo state --scene --world country --options town=village --seed 7 --home town --hour 23 --name town-night --bench
```

(`--seed`: the same town, neighbours and household each time; `--home town`: a home for sale in the main town; `--home flat`: a flat for sale, so the game starts in a flat.) With `--scene bigworld` the set is the drawing alone, as every other set is: the interface hidden, the village played. `--scenarios town-day` times the menus' town held from the main menu's angle (`cam=town&hour=16.5`, the `town-day` pose); the town view from a height is `--scenarios wide --extra radius=783` (the wide orbit's path from that far; 400 alike). `--scenarios town-zoom` times the zoom itself (`cam=zoom`): from the home at the game's opening 24 m out to 900 m and back in, once in 60 s, the distance changing by the same share each second, in `--scene bigworld` for 60 s unless the command line gives a scene or `--secs`. The camera first stays at 24 m over the place for 2.5 s, so the lot there is the focus (drawn in full), as the home is when a player zooms out of it: from the town view no lot becomes one. The camera's poses are the game's own: its tilt is held in the town view's range, its target over land, so `over=home` at 900 m is held nearer the world's middle than the home is.

**One client.** Every bench opens the Rust client's page, `/`, from a build with the bench hooks. WebGPU alone, Chromium without `--enable-unsafe-webgpu` (what players have; `--enable-webgpu-developer-features` alone gives full-precision GPU timestamps), at least 5 s of warm-up (wasm tier-up). Each row of `results.json` has `client` and `schema: 2`; a row without them is schema 1, the old TypeScript client's. `cargo webbench render --table <results.json>` prints the table of a file again, an old one too. Every hook call in a page is awaited (`await window.__world()`); **`--hud 1`**: the bench page keeps the game's interface only when asked (`hud=1` or `hud=game`), so `--hud 1` against `--hud 0` is the interface's cost a frame.

**The Rust client's GPU time by pass** (the tables of `render` and `gameplay` give every time as the rate it allows, a second over it: frames a second, passes a second; the raw JSON keeps ms) A run's `results.md` ends with a second table, one column a pass name (`compute`, `sun still`, `sun movers`, `lamp layer`, `mirror…`, `prepass`, `contact`, `main`, `bloom half|first|down|up`, `compose`, `present`): the pass' **own** time a frame (the part of the frame that ended with it; own times add up to `busy`), then in brackets the mean stamp of one pass (on Apple GPUs a stamp holds the fragment work of the passes before it), `×n` where a frame has several and the share of frames where not every frame has it (`gpu.passes` of a row: `own`, `ms`, `count`, `share`, `frames`). Three things to know before reading a GPU time: **(1)** at vsync Apple's GPU lowers its clock under a light load, so the same frame reads 1.5 to 5.5 ms from session to session: a cost is judged **without vsync on the main thread**, where a frame runs alone at the full clock, `cargo webbench render --throughput --warmup 12 --extra 'thread=main' …` (runs of one session agree within 1 %, sessions within about 3 %; compare by `gpu.frame.p50` and take two builds in one session); **(2)** a row whose `gpu.overlapped` is set (frames a second in the thousands: the frames ran over each other) is not a time, run it again, and `--throughput` without `thread=main` always is (a worker's frame callbacks have nothing holding them back); **(3)** the bench draws every refresh (`cap=0`), `fps` counts frames drawn, and the warm-up starts at the scene's first drawn frame.

**One page, many poses.** A bench page (`?bench=<scene>`) answers `window.__bench` once `__benchReady` is set (`crates/client/app/src/bench`; a game page, `/?lot=1&state=…`, has it too, its camera the player's until the first `pose`): `pose({cam, at, radius, beta, alpha, tx, tz, over, walls, townCentre})` holds the camera there (a whole pose: what it leaves out is the URL's default), `hour(h | null)` lights it at that hour at once (the sun's map told, the birds settled again), `freeze(on)` stops time or lets it go on, `settle({limitMs})` waits until the picture is ready (the town view's 2.5 s near over its spot whenever its pose changes, so the lot there is the focus as on a page opened there; the files and the street streamed in; nothing building; the textures; the birds; 1.6 s after a new hour or a town view come out to, for the windows that follow who is up; three frames), `counts(frames)` sums the frame probe's draws and triangles over the next frames (means, the median frame's draws, and the sun's map's redraws and why: `sunShadowWhy`), `walls(mode)`, `view()`, `release()` (the camera the player's again), `reset()` (the page's own pose, hour and freeze) and `idle(on)` (nothing drawn). `cargo webbench render --shots` opens one page per scene × preset × diagnostic and steps it through its poses and hours, the town view's poses over the home first (the game opens on the home, so it is the focus as on a page opened there, and the camera then goes once to the centre, as a page opened there does; the other way round the lots round the home come back dressed otherwise, 0.2 % of the picture); the menus' town and Build mode keep a page each, and `--reload-per-pose` opens a page for every picture. On 2026-11-20 (M3 Pro, WebGL, Medium, 1920 × 1080, a loaded machine) the town set of `--scene town-day` (18 poses) took 81 s on one page against 503 s reloaded, and the play set 67 s against 268 s. The pictures were the reloaded ones to the pixel but for a few: in the town set at most 9 pixels a picture (in 5 of 10 compared), and in the play set up to 101 pixels in 5 of 12 (a bird at night, a few far trees); two runs of the town scene's own sets differ by up to 0.09 % from each other (its cars stand elsewhere: the frozen moment differs run to run).

**Bench time: states and fixed steps.** To count what a moment of the game draws without waiting for it, and the same every time:

```sh
# The town-day moment, made without a browser (about 50 s the first time, at once from then on)
cargo state --scene --world country --options town=town --seed 7 --home town --hour 13 --name town-day --bench
# Or a world's code at a moment of its first day
cargo state --code country-lrstm-7 --home house --at 1:12:55 --name lrstm-1255 --bench
```

In a page (`/?bench=…` or a game page, from the console): `await __bench.load('town-day')` swaps the game for that state as Continue opens a save (no page load: 6 to 8 s on 2026-11-20 against about 15 s for the first game a page opens), `__bench.pose({cam: 'over', over: 'home', radius: 24})`, then `await __bench.run(600)` draws exactly 600 frames, each after exactly one tick (`{ticks: n}`: n), as fast as the machine draws them (600 in about 5 s), and gives each frame's draws, sun-map draws and triangles, the frames whose sun picture of the still casters was drawn again and why (`sunShadowWhy`), and a fingerprint (`hash`). `__bench.step(n)` holds the page in fixed steps, `step(null)` lets it go, `__bench.state()` saves the moment as it is. On a game page `run(frames, {pose: {over: 'home' | 'centre', radius}})` lets the bench's camera go and holds the game's over the home or the centre itself. What makes it repeat: the sim's worker runs ticks only as frames ask, a frame shows the newest snapshot as it is, and what the renderer draws at a rate of its own (the sun's and the lamps' maps, the reflections, the lit windows) goes by the frame's time, not the wall clock's; before the first counted frame the camera is settled with the game paused and the clock held, the residents and the birds are set up afresh and the clocks of what moves only for the eye (clips, wind, clouds) start from 0. A frame that asks for a model not built yet (a prop first held) counts in `lateBuilds`: the first run of a pose in a page is a warm-up.

Use states and fixed steps for what is counted or pictured (draws, triangles, the sun map's redraws, pictures before and after a change, A against B in one build); the real-time bench and `cargo webbench gameplay` for what the wall clock measures (frame times, the GPU's time, loading, memory, how the sim keeps up). A camera moving with the wall clock (the bench's `orbit`, `roam`, `zoom` paths) doesn't repeat in fixed steps: hold it (`cam=over`, `hold=1`).

**Production bench build.** `--prod [dir]` (`render`, `gameplay`) measures a production build with the bench hooks: `cargo site --bench` (its textures as their sources with `LL_ASSETS=source`, so its pictures compare with the dev server's; without it what players get), served by `cargo serve --dir <dir>`. Use it where a check needs what players get (the release wasm, the compressed textures).

**A lean load for counting runs.** `diag=nowarm` (`--diags nowarm`, `--extra diag=…` for a measured run) leaves out the load's warm-up of a Big world's lots (a few lots built and drawn so their pipelines are made before play): a bench page was ready about 5 s sooner in `--scene bigworld` (25 and 24 s against 31 and 28) and 2.5 s sooner in `town-day` (20 and 19 s against 23 and 21; 2026-11-20, WebGL, loaded machine). Its first frames compile what the warm-up would have, so leave it out of timings of the first seconds, and its pictures are not the warmed page's (0.01 to 0.07 % of the pixels differ at 400 m): use it for draw counts and probes, not for pictures compared with ones taken without it.

**Memory, two builds.** Compare builds' memory by `cargo webbench gameplay`'s collected reads, never by a footprint read as it stands: one read before collecting and one after, at the same moment, differ by up to 2 GB (the garbage of the way in, and what Chrome's allocators keep while nothing asks for it back), and the renderer's RSS swings between 1 and 3.7 GB over a run. Collected, three runs of this tree at 1× (2026-11-20, the countryside at `country-lrstm-7`, a house, Medium on WebGPU, 300 s) gave a renderer footprint of 2,088, 2,092 and 2,051 MB (each the median of its five reads; its reads 2,023 to 2,332 MB, the one at 30 s always the highest, the way in still being given back). The GPU process's footprint moves more (1,529 to 1,639 MB): read it, but judge the renderer's. For two builds, run `gameplay --runs 3` in each tree in turn (A B, A B: a base in a worktree of its own, `tools/worktree-new.sh`, its client built), with the machine quiet meanwhile, and compare `summary.json`'s `memory.collected`. A run takes about 4 minutes (the way in, 150 s of play, four reads of 5 to 15 s); a run's collected reads agree within about 3 % from the first, so 150 s and four reads say as much as longer runs, and runs are what a comparison needs more of. A read step that fails or gets no answer in its time is named in the read's `missed` in `summary.json` and on the console, and what it would have given is left out of the medians. The bench keeps no response bodies for DevTools (`Network.enable` with no buffer): each DevTools session that enables the network keeps them in the renderer, under `partition_alloc/partitions/buffer`. `gameplay.mjs`, which this replaced, had two such sessions (Playwright's own, at Chrome's default, and its own, 50 MB): on the same build (2026-12-09, 40 s of play, two reads) its collected renderer footprint read 1,801 MB against 1,697 MB here, its `buffer` partition 148 MB against 4 MB (12 MB with a 50 MB buffer, as the first port kept). The lower figure is what a player's tab holds; footprints taken with `gameplay.mjs` read about 100 to 115 MB high and don't compare with these. Read the renderer's footprint first, the allocators for where a difference is (`partition_alloc/partitions/array_buffer`: typed arrays, the geometry kept on the CPU; `v8`: the JS heaps; `gpu`: the GPU's buffers seen from the page; `malloc`), and the counts for how much more world there is: two builds can read the same code into different towns.

**One browser, kept.** `cargo webbench render` launches its browser once per invocation, with a profile under `bench-results/.browser/` (named after the port, so two runs on their own ports don't share one), and opens each page in a window of its own. The HTTP cache and the compiled GPU shaders carry over from page to page and to later invocations, which shortens the loads and shader compiles before a warm-up, not what is measured; the site's own storage is cleared before every page, so each starts as a new player's would. `--fresh` gives every page a fresh profile with nothing kept. `--jobs <file.json>` takes a JSON list of command lines (each an array of the options above) and runs them in one go, sharing one `cargo serve` per kind and one browser per kind:

```json
[
  ["--shots", "bench-results/new/shots", "--headless", "--presets", "low,medium,high"],
  ["--shots", "bench-results/new/pages", "--pages", "gallery-objects,clips", "--diags", "none,albedo,normals", "--headless"],
  ["--compare", "bench-results/base/shots", "bench-results/new/shots", "--out", "bench-results/new/shots-diff"]
]
```

```sh
# The production bench build (`cargo site --bench`), presets, no vsync, median of 3
cargo webbench render --prod --presets low,medium,high --scenarios orbit-day,orbit-night --throughput --runs 3

# What a feature costs: Medium with and without shadows and nature
cargo webbench render --prod --presets medium --diags none,noshadows,nonature --throughput --runs 3

# At 3x CPU slow-down (CDP), standing in for slower laptops
cargo webbench render --prod --throttle 1,3

# Does Medium still look the same? Shots of a change against shots of the base
cargo webbench render --prod --shots /tmp/shots-new --presets medium
cargo webbench render --compare /tmp/shots-base /tmp/shots-new --out /tmp/shots-diff

# A new scene (the bench's village)
cargo state --scene --world country --hour 18 --seed 7 --name village --bench

# The real game (a debug state), 90 s at super speed (4: 30×, 60× in quiet hours), Medium
cargo webbench profile --state family-check --speed 4 --secs 90 --preset medium
```

The options are documented at the top of each subcommand's module (`crates/bench/src`). To compare two builds, measure them back to back on the same machine, with nothing else running, and take medians of at least 3 runs; GPU frame times on Apple hardware vary by about ±1 ms (tens of frames a second) between runs. A GPU time marked `(overlapped)` is not one: the frame's stamps ran longer than the time between frames (on Metal the town view's bloom chain at night read 62 ms a frame at 95 fps uncapped, 2026-11-27), so judge that run by its frame times and by `diag=` runs against each other. Shots of two runs of the same build taken in a window differed by at most 1 of 255 in a few pixels, apart from a far road's lane markings; headless ones in at most 0.12 % of their pixels (above).

On a laptop without the repo, open the deployed game instead, e.g. `https://krecks.github.io/idyll-lives/?bench=village&quality=low&hour=13&res=1`, and press "Copy result" when it's done.

# The gameplay baseline (cold, from process start)

`cargo webbench gameplay` measures what a player actually gets: the menus, the load of the village save, and `--secs`
(150 by default) of play at 1× speed, with the frame times, CPU, GPU, memory and I/O of that session.

```sh
# Two cold runs of five minutes each (about 12 minutes in all), WebGPU, Medium
cargo webbench gameplay --runs 2 --secs 300

# One warm run: the same browser context and its cache kept from the run before
cargo webbench gameplay --warm

# Low, a fixed seed, a shorter window
cargo webbench gameplay --preset low --seed 7 --secs 60
```

The stages are timed from the process starting: the dev server (started here unless one answers on the
port), the browser launch, the main menu, the save Continued
(`.hud-root` up), then the steady window, which fails unless it covers `--secs` and the samples do too.
Memory is reported per process as well as summed: the renderer (the tab running the game) is the number
to read, the tree sum is a ceiling (shared pages count once per process), and the renderer's
`phys_footprint` at the edges of the window is what Activity Monitor would show. Every renderer process
is counted (`renderers RSS`), because a worker can be a process of its own. Two more numbers come from the
page itself: `GPU memory` (the client's own count of what the device holds, textures and buffers) and
`sim WASM` (the simulation worker's linear memory, as the worker reports it once a second — the main
thread cannot read another thread's memory). Each worker's own V8 heap (`workers` at the boundaries and reads,
`workersHeapMB`/`workersBackingMB` summed in every sample) is read on its own DevTools session.

`summary.json`: `environment` and `runs[]`, each with `run`, `runType`, `browserVersion`, `url`, `seed`, `played`,
`preset`, `hud`, `viewport`, `timeline` (ms: launch, startup, entry, play, reads), `backend`, `presetDrawn`,
`renderSize`, `pageLog`, `stages` (per stage, each metric's `min`/`mean`/`median`/`p95`/`p99`/`max`/`n`),
`memory`, `heapSites`, `entryHeapSites`, `workersSeen` (`worker`, `stage`, `at` ms from the start), `net`, `perf`,
`raw` and `samples`. `memory` has `series` (a line a steady second: `rendererMB`, `renderersMB`, `treeMB`, `gpuMB`,
`heapMB`, `backingMB`, `heapTotalMB`, `workersHeapMB`, `workersBackingMB`, `vramMB`, `vramTexMB`, `vramGeomMB`,
`simMemoryMB`, `domNodes`), each of them flat as `<name>StartMB`, `EndMB`, `PeakMB` and `GrowthMB` (`domNodesStart`,
…), `entrySamples`, `entryPeak`, `reads`, `collected` and `boundaries` (each with `canvases`, `canvasMB`,
`canvasLargest`, `workers`, the dump and the census). `--heapprofile` samples the JS heap through the steady
window and reports the 20 call sites that kept the most (writes `heapprofile.json`). `--help` lists every
option.
The hook it reads, `window.__gameStats()`, is a bench build's: it hands back the client's own `stats()`
with the GPU timer on. The interface is shown; `--hud 0` hides it for a quieter frame.

# Checking things in the browser

`cargo webbench check` takes the screenshots an object task needs, headless on the real GPU and at 1 % volume, with
the camera never taking over on its own (the director's delay 0) and free will off (`--free-will` keeps
it). It starts its own `cargo serve` from this checkout on the port you give (`--port`), or uses `--url` of a server
you started yourself. Pictures, and `<what>-<run>.json` with what each one shows (and, per job, every HTTP
error, failed request, page error and console error), go to `bench-results/check-<time>/` or `--out <dir>`;
`<run>` is `--name <run>`, else the time the run started, so runs into one `--out` keep their logs.
Before any page it fetches the asset manifest through the server and stops unless it answers 200.
It runs on the Rust client (`/?lot=1&state=…`, a `cargo client-loader --dev --bench` build; `cargo assets`'
output served as `?opt=`): the content read through `__content()`, a model's crown bounds from `objectBox`
(`objectPoints` is refused there), the stream waited for with `__bench.settle()`. `places` shoots by
`--places`/`--all` only (its `template` is null). For a model on its own use the Rust client's dev pages
(`cargo webbench render --shots --pages`, `/?gallery=1`, `/?dev=clips`).

| Check | Does |
|---|---|
| `play` | Opens `?state=<--state, default bathroom-check>`, adds money (and `--skills`), then for each of `--use-existing a,b` and `--objects a,b@x,z,rot,…` (or `--objects-file <path>`, below) on the same page: buys its `--with` helpers and it (or takes the state's own), runs each `--use` (`all`, the default, an interaction id, an index, or `ripe` for the uses offered only when a crop is ripe) for `--sim`, takes `--shots` (3) pictures `--every` (1000) ms once the resident is using it, framing the object (or with `--shot-idle` a picture of it as bought first, and `--top` the camera above; `--views` 2–4 takes that many angles per picture), then sells what it bought and the resident walks back to where they started. One JSON line per use in `<out>/play-<run>.jsonl`. |
| `places` | The named places' lots (`?state=<--state, default visitable>`, paused): for one place per layout, or `--places a,b` by name, or `--all`, pictures of it closed from outside (`<layout>-closed-<tag>`, drawn as its kind's building), looked inside (`-inside-`) and, for the hotel, the school and the town hall, upstairs (`-upstairs-`); `--views far` adds it looked inside from the town view at 150 m. Each from its entry side, framed on its walls' box. `--tag` ends every name (default `day`, `night` on a `*-night` state); run once per state. The state: `cargo state --scene --world country --options town=town --seed 7 --home town --hour 13 --name visitable` (into `debug-states/`). `places-<run>.json` lists every place found. |
| `sheet` | Contact sheets of an evidence folder, for reading it a sheet at a time rather than shot by shot: `--dir bench-results/review/<cat>` writes `<dir>/sheets/obj-<id>.png` per object (up to 6 of its pictures, 2 × 2 or 3 × 2: gallery, game camera, a play shot in use, the clip held open, then a close-up, a night shot, other clip framings and the other uses) and `age-<id>.png` (`-2`, `-3`, …) with its pose shots (`/?dev=poses`), and play shots from folders named for a life stage, side by side by stage. Each picture is labelled with its path. Pictures are found by the names `gallery`, `clips`, `play` and the pose shots give them (`gallery-<model>`, `gallery-game-<model>`, `clips-<model>-<clip>-t<t>`, `<id>-<use>-NN`, `poses-…-<stage>-…-<id>`, or ending in one of the poses page's own station labels (`crates/client/app/src/dev/poses.rs`), `poses-only-child-4-feed_baby`: the crib's), anywhere in the folder, the newest of a name taken twice; the objects from `--ids` or `--ids-file`, else `../lists/<cat>.txt` (or `.models.txt`), else the ids in backticks that open `index.md`'s rows. Composed as a page of `<img>` tiles in the headless browser and screenshotted (no ffmpeg, no server: no `--port`); 1600 wide, about 1000 high for 2 × 2 and 700 for 3 × 2. About 0.2 s a sheet. |

`play` in more detail:
- **Where.** `def@x,z,rot`, else `--at`, else on a `review-*` state (`review-stage`, `-night`,
  `review-garden`) a free spot by the object's layer and footprint (below), else wherever the game
  finds room (things on a surface always go there: the stage's counter).
- **Objects file.** One thing a line, `#` comments:
  `def[@x,z,rot | @existing] [with helper[@x,z,rot] helper…]`, e.g.
  `officeChair with deskSimple@10,13,2`, `cafeChair with cafeTable@10,13,0`,
  `stoolBarHigh with counter@10,13,0` (a stool needs a counter or a bar, not a table; the counter's
  back to it, as a counter facing the stool would have its front tile blocked), `crib@existing`.
- **Helpers.** `--with deskSimple@10,13,2,…` (for every object) and a line's `with …` (added to them):
  bought before the object, where given or wherever the game finds room, kept while its uses run, sold
  after it (a helper that can't be bought fails the object, `helper not bought`). On the stage the
  object stands at `(10 − ⌊w/2⌋, 12 − ⌊d/2⌋, 0)` facing +z, so a table or desk in front of a chair goes
  at z = 13, facing it (rot 2) for a desk. Records name them (`with`). The stage's own kitchen (a
  fridge, a coffee machine, a counter) needs no helpers for cooking or coffee.
- **The state's own.** `--use-existing crib,garden.tomatoes` (or `def@existing` in the file): the first
  object of that kind the state has (the stage's crib with the baby in it, `review-garden`'s ripe
  crops), run before the `--objects`, never sold (records: `existing: true`).
- **Skills.** `--skills cooking=5,creativity=3` sets the resident's skills each time the state opens
  (`Command::SetSkill`, debug only, as `addFunds`; an id the content doesn't have stops the run).
  Records carry them (`skills`).
- **Needs and bonds.** `--needs bladder=0.1,all=0.6` sets needs (`Command::SetNeed`; `all` first, then the
  rest) and `--bond 0:1:friendship=60/romance=40/chemistry=0.5/partners` how two residents stand with each
  other, both ways (`Command::SetBond`; several with commas), each time the state opens, for the residents
  of `--sims`. Both debug only, as `setSkill`. Only grown-ups who aren't family can be set in love or partners
  (the game lets nobody else court): in `review-stage` everyone is family; `crowded-garden`'s Ada and Ben aren't.
- **Two or more residents.** `--sims 0,1` (instead of `--sim`): each does the use, a moment after the one
  before, and the pictures wait until they all are at it (the seesaw, ping-pong, two at a pool table, the
  climbing frame). The first is the one watched and framed (`before`, `after`); the others are in each
  picture's info and the record's `others`, and `together` says whether they all got to it. All go back to
  where they started.
- **Socials and the phone.** `--social chat,joke --sims 0,1`: no object; the first starts each social
  (content `socials` id) with the second, the state opened afresh for each; `--phone call,text --sims 0,1`
  each phone action (`phone.actions`) with the second as the contact (`browse` with nobody). Under way when
  they're talking with the other (the snapshot's `partner`) or the phone's animation plays; then `--shots`
  pictures following the first, the camera on them before it starts. One record each (`social` or `phone`,
  `outcome`, `startedAfter` in s, `with`, `others`); a refusal is `refused: <the game's toast>` at once. Nobody phones someone
  on the same lot ("right here"): in `bathroom-check` resident 1 lives in another house.
- **Waiting.** For every loading screen ("Moving in", "Getting ready", "Drawing portraits", "Building the
  world", "Warming up") before each buy and each picture; `goto` times out at 90 s. A use's cap (`--wait`,
  60 s) counts from when it is sent; a use nobody takes on (nothing in the resident's queue for 4 s: a
  baby's use, one needing a skill or something near) fails at once. The game's toasts meanwhile (why
  a buy or a use was refused: "needs a table", "would hang over the edge") go into the record
  (`toasts`) and a failed buy's error.
- **Speed.** `--walk` (3 = 10×, never more) on the way, `--speed` (1) from 3 tiles off the object once
  the resident is going to it, as short uses are over between frames at 30× (a cook's steps at the
  fridge and the counter go fast too).
- **Logging.** In the page, every animation frame: each clip on the object (`__renderer.objectClips(id)`: its kind,
  length, furthest time, and when it moved, was open and back at rest) and each change in the
  resident's pose, `using`, animation and use. A record holds the object, the use (and its pose and anim),
  where it stands, `outcome` (`using`, `not taken`, `timeout`, `skipped`, `not bought`, `no uses`), when
  they were using it, `played` (clips that moved, not the ambient, growth, night or clock ones), each
  picture's file with the pose, how far they stand from its nearest face (`distance`), the clips and the object's place then, the needs before and after, timings,
  fps and errors.
- **Open things.** A use that needs the object open or closed (`when`) is set up with the use that
  leaves it so (fold the wall bed down first), and anything left open is shut before it is sold. The
  helper uses are records too (`helper: open|close`).
- **Failures.** Each object gets one retry of what failed (afresh from the state unless all were uses not
  taken); then the failure is recorded and the run goes on. A crop's "when ripe" uses are skipped unless
  it is ripe (bought new, it is just planted: `--use-existing garden.vegPatch --use ripe` on
  `review-garden`, whose crops are ripe); asked for by name they run anyway and the game says why not
  ("the vegetable patch isn't ripe yet"). Each record says the crop's stage it found (`growth`: 0
  planted, 1 growing, 2 ripe, 3 picked). The state is opened again when the resident's lowest need is
  below 0.25.
- **Camera.** `__controls.follow(null)`, aimed at the footprint's middle from in front and 0.7 rad to the
  side, set again before each picture; `--alpha --beta --radius --y` override, and `--top` looks down
  from above (who sits where at a table; the game camera stops at 1.35 rad). `--views 2`–`4` takes that
  many angles of each use-loop picture off the aimed one — the front, then round the back (a use from
  behind the thing), above (a seat, a top, what the hands are at) and low (a door's foot, a drawer's
  runner) — named `<object>-v2`… and each record's `angle` says which; the first is unchanged. The radius is the
  larger of what the footprint needs and what the model as drawn needs to be whole in the picture
  inside the HUD (`__check.fit` over its vertices where the renderer hands them out; the Rust renderer keeps
  none, so it is the height from `__renderer.objectBox`); a model over 1.6 m is looked at halfway up. Not drawn yet: a guess.
  The game camera comes no nearer than 6. Records give the view (`view`: the pose, the model's height
  and bounds, and where they came from). The old single object (`--object deskSimple --at 23,14,0
  --use sit`, 6 shots 500 ms apart) still follows the resident, as does `--follow`.
- **Light.** `--hour 12` fixes the renderer's light (the state sets the clock); on a `*-night` state
  there's no default, so the light is the sim's clock's; `--hour state` for that anywhere.
- **On the way.** `--walk-shots <n>` takes up to `n` pictures before the use begins
  (`<def>-<use>-walk-00.png`), `--every` ms apart, stopping as the resident starts using it: the walk
  itself, and a door's swing as their hand takes the handle (`0.45 s`, over by the first picture of a
  use). With `--every 0` they are as fast as the page draws, a frame every ~0.07 s on `review-stage`.
- **Names.** Pictures are `<def>-<use>-<n>.png` (a kind used twice in a run: with its place; its
  `--with` helpers after it, `chair-with-coffeeTable-sit-01.png`); with
  `--name <run>` they start with it, so runs (an adult's, then a child's) into one `--out` keep theirs.
  A picture written over from an earlier run is said once.

Common options: `--quality low|medium|high` (`?quality=`), `--size 1280x800`,
`--extra 'k=v&k=v'`, `--headed` (a window, only to measure timing).

```sh
cargo webbench check play --port 5227 --state review-stage --objects toilet,fridge,bed,dartboard@15,12,3 --use all
cargo webbench check play --port 5227 --state review-stage --objects-file /path/to/kitchen.txt
cargo webbench check play --port 5227 --state review-stage --objects officeChair --with deskSimple@10,13,2 --name chair
cargo webbench check play --port 5227 --state review-stage --objects cafeChair --use coffee --with cafeTable@10,13,0
cargo webbench check play --port 5227 --state review-stage --use-existing crib --sim 4 --name crib-elder
cargo webbench check play --port 5227 --state review-stage --objects chefStove --skills cooking=5
cargo webbench check play --port 5227 --state crowded-garden --use-existing seesaw --sims 2,3 --name seesaw   # Dee and Fin (9, 7): a seesaw is a child's
cargo webbench check play --port 5227 --state crowded-garden --social chat,hug,kiss --sims 0,1 --bond 0:1:friendship=80/romance=70/partners
cargo webbench check play --port 5227 --state bathroom-check --phone call,text --sims 0,1 --bond 0:1:friendship=50 --needs all=0.6
cargo webbench check play --port 5227 --state review-garden --use-existing garden.tomatoes,raisedBed --use harvest
cargo webbench check play --port 5227 --state review-garden --use-existing garden.vegPatch --use ripe   # every use offered only when ripe
cargo webbench check play --port 5227 --state review-stage-night --objects telescope@10,22,0,lamp
cargo webbench check play --port 5227 --object toiletClassic --at 23,14,0 --use use --shots 6 --every 500
cargo webbench check play --port 5227 --object toiletClassic --at 24,17,1 --state office-night --quality low
```

On the test run of 2026-10-21 (headless, Medium, one core) an object took 9–26 s with all its uses (a
use 3–9 s: walking there 3–5 s, then 3 pictures), the state 8 s to open.

## Debug pages

The Rust client's dev pages on a dev build (`cargo client-loader --dev --bench`): `/?gallery=1&…` and `/?dev=<characters|clips|poses|previews>&…`; `cargo webbench render --shots --pages` shoots them (`crates/bench/src/render.rs` `PAGES` has their flags).

## States for checks

The simulation's tests write these with `DUMP_STATES=1 cargo test -p sim-core --test sim check_states::`
(`crates/sim-core/tests/sim/check_states.rs`) into `debug-states/` (gitignored); open one with
`/?lot=1&state=<name>` on the dev server. Each test checks its state is still fit for use as content changes.

| State | What's in it |
|---|---|
| `bathroom-check` | The house of the town `wants.rs` makes (seed 21), 10:00 on day 1. Resident 0 at home, doing nothing, no job, free will off, every need at 0.8: nothing pulls them away from a `use`, and a use that fills a need lasts (a full need ends it at once). $1,000,000. Free wall in the living room at `[23, 14, rot]` and `[24, 17, rot]`. |
| `needy-check` | The same with free will on and low needs (bladder 0.05, hunger 0.2, energy 0.25, hygiene 0.3, the rest 0.5): they go to the toilet, then eat, wash and sleep on their own. |
| `office-night` | `bathroom-check` at 21:30: lamps lit, night lighting. |
| `town-things` | A public lot ("Town things", plot 1: `__showPlot(1)`) with every community thing in rows by group (street, playground, stalls, farm; the shops against a wall at the back), all facing the street, beside a home with a small house. Resident 0 stands at the lot's front, free will off, needs at 0.8. |
| `town-street`, `town-street-night` | `town-things` with a street along the front of both lots (`world.meta.streets`, as a generated town's: the road, the pavements and their props), the lots 6 tiles back; `-night` at 22:00, the street lamps and windows lit. |
| `vendors-park`, `vendors-market`, `vendors-cafe`, `vendors-grocer`, `vendors-bakery` | A town place (`houses.json` `parks`) on plot 1 (`__showPlot(1)`) beside an empty home lot, 11:30 on day 1: everyone serving there at work (sim-core `staff.rs`; the hot dog stand from 11:00). Ada (0) and Bo (1) at the home's front, free will off, $500. `-night`: the same at 21:30, everyone gone home and the posts closed (`public_places.rs` `vendor_states_for_play`). |
| `review-stage` | For looking at one thing after another (`play --objects`): an empty 32 × 32 home lot, the street at z = 0, with one walled room from `(4, 6)` to `(16, 18)` (12 × 12 tiles; the door at `x = 5` in the front wall, windows at `z = 14, 15` in the left wall; a crib at `(13, 6)`; along the right wall, facing −x, a counter at `(15, 7)` for things on a top, a fridge at `(15, 8)` and a coffee machine at `(15, 9)`, so cooking at a stove bought and coffee at a table need nothing more) and a garden behind it. One resident per life stage, ids 0–5: adult (40), young adult (22), teen (15), child (8), elder (70), baby (0.5, in the crib); all but the baby in the front yard from `(20.5, 3.5)`. Saturday 10:00, free will off, every need at 0.5 (a use that fills one lasts), $1,000,000. Free spots for a thing of footprint `w × d` (as `play` places them by default, on every `review-*` state; all checked with the kitchen in, 2026-10-21): **floor** in the middle `(10 − ⌊w/2⌋, 12 − ⌊d/2⌋, 0)` (also rugs and ceiling things); **back wall** inside `(10 − ⌊w/2⌋, 18 − d, 2)` (wall things, and floor things that fill a wall or stand against one: fridges, wall beds, wardrobes, a wall-hung toilet); **windows** `(4, 14, 1)` (curtains); **left wall** `(4, 8–12, 1)`; **right wall** `(16 − d, 10–16, 3)`; **front wall** `(7–12, 6, 0)`; **back wall outside** `(4–15, 18, 0)`; **garden** `(10 − ⌊w/2⌋, 22, 0)` (outdoor things, up to 6 × 6; free from z = 19 to 31, and x = 18 to 31 beside the room). The kitchen at `(15, 7–9, 3)` and the crib are outside them all. |
| `review-stage-night` | `review-stage` at 22:00 on the same Saturday (the clock set, not run, so nobody ages): night lighting by the sim's own clock (`play` sets no `--hour` on a `*-night` state). The lamps as the game leaves them: with free will off nobody switches one, and a lamp bought comes on. For stargazing, lamps, night clips. |
| `review-baby` | `review-stage` with a dining table for six (`tableDining4`) at `(8, 12)` and the high chair pulled up to its front at `(8, 13, 2)`, Eve's (5) hunger and bladder at 0.25: Ada's (0) *Feed the baby* at the crib carries Eve to the high chair and feeds her there (by day), *Change the baby* is at the crib's changing table. |
| `review-garden` | `review-stage` with every crop kind (content `grows`, in content order: the apple tree, the lemon tree, `garden.vegPatch`, `garden.tomatoes`, `garden.strawberries`, `garden.pumpkins`, `raisedBed`, `natureLover.veggieBed`) in a row at the back of the garden, `(2, 29)`, `(5, 29)`, … every 3 tiles, facing the house, all ripe (a crop comes ripe with a lot; one bought is just planted). For their "when ripe" uses: `--use-existing <def>`. A harvested crop lies fallow until the state is opened again. The garden's free spot holds up to 6 × 6 (z 22–27). |
| `crowded-garden` | A 22 × 26 home lot with one walled room at the front (doors front and back) and its back garden from `(5, 14)` to `(15, 22)` packed with garden things at random, every way round (crops, plants, beds, trees, seats, the fire pit, a picnic table, swings: only what buying allowed). Ada (0), Ben (1), Dee (2, child) and Fin (3, child) in the front yard, Saturday 12:00, free will off, needs at 0.5. The first `sunLounger`, at `(10, 16)` facing −z, has both sides shut in and only its foot free: `--use-existing sunLounger`. |
| `review-resized` | `crowded-garden`'s house and household with things that have moving parts bought resized (`Command::Buy` with `size` and `tall`), each against a wall of the room: a `fridge` at `(4, 10, 2)` 200 × 100 cm and 30 cm taller, a `toilet` at `(7, 10, 2)` 25 cm taller, a `filingCabinet` at `(13, 10, 2)` 40 cm taller, a `laundryWasher` at `(16, 10, 2)` 200 × 100 cm and 20 cm taller, a `wallBed` at `(12, 3, 0)` 300 × 300 cm and 30 cm taller; needs at 0.5. For their clips with a resize (resizing is off in Buy mode): `--use-existing fridge,toilet,filingCabinet,laundryWasher,wallBed`. `review-resized-base`: the same at their own size. |

A state keeps its own free will as the page opens (`?state=`: the game's Free will setting is sent only once it's
changed). Needs and how two residents stand with each other: `__send({type: 'setNeed', sim, need, value})` (`need`
`all` for every one) and `__send({type: 'setBond', a, b, friendship?, romance?, chemistry?, partners?})`. Other
states the tests write: `wants-asking` (its resident is asking to buy something and doesn't take a `use`),
`group-talk`, `basement`, `water-sounds` and more (`grep -rn dump_state crates/sim-core/tests`).

## Hooks on a bench build

| Hook | Does |
|---|---|
| `__sims()` | Every resident as the newest snapshot shows them: `x`, `z`, `storey`, `yaw`, `pose` (`stand`, `sit`, `lie`), `moving`, the `object` they use or walk to (`__world().objects` id), its `def` and `interaction` ids, `using` (at it, not walking), `action` (the animation), `held`, `recipe`, `partner`, `ride` (the bike or e-scooter they ride, by object id), `needs` by id (the player's household and the inspected), `doing` and `queue` (as the resident's panel). Wait on it rather than timing screenshots: poll `(await __sims())[0]` until it is `using` with `pose === 'sit'`. |
| `__world()` | The lot as drawn: objects (a lamp's or a fire's with `off`), walls, plots, `meta` (the streets). |
| `__send(command)` | Any simulation command: `buy`, `use`, `setAutonomy`, `setSpeed`, `cancel`, `adopt`… |
| `__addFunds(amount)` | Money for the player's household (negative takes it away); for long sessions, where buys start failing ("not bought"). |
| `__camera(pose?)` | Reads the camera's pose; with a (partial) pose `{alpha, beta, radius, target: [x, y, z]}` or `{y}` (the height it looks at) puts it there. Stops the camera watching on its own. The radius goes from 6 m out to 900 m (`cameraInfo().radius`); past 120 m it is the town view, which holds the tilt between 0.6 and 1.0 and the target over land, so read the pose back to see where the camera is. |
| `__controls.follow(id, view?)` | The camera follows a resident; `view` `{radius, beta, alpha, y}` also zooms and aims (a dartboard above the resident: `y: 1.6`). `follow(null)` stops, the view staying on the lot it shows (the game's own Follow goes back home). The rest of `__controls` is the HUD's controls. |
| `__content` | The game's content: `__content('object', '<id>').interactions` for interaction indices. |
| `__renderer` | The renderer's hooks the tools use: `objectClips(id)` (the clips playing on an object), `objectMotions(id)`, `objectBox(id)` (its height and bottom as drawn), `cameraInfo()` (lens and limits). `objectPoints` and `keepRoof` are refused: the Rust renderer keeps no copy of a model's vertices and has no roof switch. |
| `__showPlot(i)`, `__items()`, `__crash(what)` | Look at another lot; the food and dishes about; fail on purpose. |
| `__places()`, `__lookInside(name, storey?)` | Every named place with a lot of its own (name, kind, plot, the layout it was stamped from, its lot, storeys and hours), and one looked inside by name as its card's Look inside does, on that storey (0: the ground). |
| `__voices.say(id, text)` | Resident `id` says `text` now, as an answer is said (the voices on and loaded): `webbench voices`. |
| `__land.stroke(tool, [[x, z]...], radius, strength, height?)` | New game's step 1 (once "Shape the land" is chosen) and the game's Land tab (once it has surveyed the land): a stroke through the player's own editor, a point a frame, the brush held 1/60 s between points; in the game sent and paid as the player's, answered once the game took it. Its answer: `changed`, `frames` (ms between its points), `hint`. With it `__land.stats()` (`cols`, `rows`, `undo`, `redo`, `changed`), `__land.sample([[x, z]...])` (each `[height, wet, free, cover]`), `__land.findFree(radius, [x, z]?)`, `__land.nearestRoad(x, z, kind?)` (`at`, `along`, `width`, `bridges`); step 1's `__land.look(x, z, radius)` (its camera over a point), the game's `__land.simWet(x, z)` (the simulation's water mask). Undo and redo in the game: `__controls.undo()`, `redo()`. |
| `hud=0` (URL) | The interface hidden (the top bar, the household strip, what's over the world, toasts), on any page: pictures of the world alone. |

## Sharing one machine with other sessions

Several sessions (and agents) often work at once, each in its own worktree:

- **Ports.** Start your own dev server (`cargo serve --port <n>`) from your own checkout, on a port of
  your own; it takes the first free port from `<n>` and prints it. Never use a server another session
  started: a `curl` or browser would answer from someone else's code. A port given up is soon taken by someone else: pick a fresh one
  each run, and stop your server when you're done. `cargo webbench check --port` refuses a port in use.
- **Worktrees.** Copy `debug-states/` into a worktree (a run can change a shared state); `tools/worktree-new.sh` seeds `target/` and `web/node_modules`.
- **Reloads.** Other sessions' builds in a shared checkout change what the dev server serves mid-run, and a
  content file being written can be invalid for a moment ("the game data failed to load"). Work in a
  worktree; if a run fails that way, run it again.
- **Scratch.** Give every session or agent its own folder in the scratchpad (as with ports): parallel
  agents writing helper scripts into one folder overwrote each other's. Keep screenshots, copies of
  content and probes there, never in the repo.
- **Shared files.** Write a shared file only after its new text is built and parsed (`t = fix(s);
  json.loads(t); open(p, 'w').write(t)`: opening it for writing first empties it, and once emptied
  `furniture.json`).
