# SMALL-1 Four small points from next-steps.md

Branch `p5/small-1` (worktree `idyll-lives-worktrees/p5-small-1`), from `feat/render-rs` 60cdc7d0b. Not a plan row:
four points of `render-plan/next-steps.md` (A-05B's and FIX-P4-A's open points), each in its own commit. Builds on
the M1 (`m1-wasm.sh`, `m1-run.sh`), browsers on this Mac (M3 Pro, Chromium 156 headless on the real GPU).

**Result: accepted.** All four done.

## 1. The Vite/Pages build's `/rs/` reads its bundle (4924a2d44)

`rustClient().writeBundle` (`web/vite.config.ts`) now stamps the copied `dist/rs/index.html` as `cargo site`'s
`stamp_page` does: its one `../bundle.json?v=dev` becomes `../bundle.json?v=<BUILD_ID>` (the id the isolation worker
is stamped with); a page without exactly one is an error that fails the build.

Checked on a Vite build (`vite build` on the M1, its `cargo client-loader` release) served as Pages serves it:
`dist/rs/index.html` names `bundle.json?v=unknown-mx3xzvtk`, the same id as `dist/isolation-sw.js`'s `BUILD`.
`rs-sw.mjs --site web/dist --browsers chromium`: **13/13**, among them "the client asked for
`bundle.json?v=unknown-mx3xzvtk`", the sweep by the client's own read, and the stream from the menu (666 models by
`?h=`, the held model asked again 20.0 s later, pill "Ready"). The TS's JavaScript isolation worker serves `/rs/` in a
Vite build, so this also shows the client reads its bundle under that worker.

- The full `bun run build` stops on the M1 at `cargo fetch-llm` (no route to huggingface.co there), and `vite build`
  alone then fails at its last step, `third-party-licenses` (`web/public/llm/.../LICENSE.txt missing`), after
  everything else is written. The `dist/` checked is that build's; the licence file is the only thing it lacks. CI
  fetches the models, so Pages is not affected.
- The id is `unknown-<time>` on the M1 (no `.git` there), as A-05B noted for `cargo site`.

## 2. Release sizes re-measured; why A-05B read 7.3 MB (acb05c2a9)

`tools/ci-wasm-size.sh` (wasm-opt as `cargo client-loader` runs it, gzip -9), builds on the M1 from this branch:

| module | release (`cargo client-loader`) | bench (`cargo client-loader --bench` = `bench,dev` features) | budget |
|---|---|---|---|
| client.wasm | **6,550,432 B gzip / 19,124,595 B raw** | 7,331,906 / 21,503,315 | 10,000,000 / 30,000,000 |
| client-shell.wasm | 82,637 / 205,974 | same | 90,000 / 400,000 |
| client-sw.wasm | 19,408 / 47,000 | same | 25,000 / 100,000 |
| client-ml.wasm | 439,111 / 1,162,531 | same | 700,000 / 3,000,000 |

- **A-05B's 7.3 MB / 21.5 MB was the bench build**, not growth: it measured after `cargo site --bench`, which builds
  the client with `bench,dev` (`site.rs`: `--bench` means both). The bench build here gives 7,331,906 / 21,503,315,
  A-05B's 7.3 / 21.5 MB; the `bench` hooks and the `dev` pages and debug modules are +782 KB gzip
  / +2.38 MB raw. The release build has neither.
- **Real growth since U-07B** (its release read 6,474,795 / 18,934,234): +75.6 KB gzip / +190 KB raw, from the code
  merged since (FIX-P4-A's New game seeding, D-02B's and FIX-SMALL's non-feature code, A-05B's bundle reader and the
  menu's stream) and point 4's bar (+232 B gzip / +731 B raw, measured: 6,550,200 before it). Against the old
  baseline (6,437,234, set at A-08) that is +1.76 %, under the 2 % check; well within budget.
- `tools/wasm-size-baseline.txt` moved to the release numbers above (client, shell, ml; sw, audio and simworker
  unchanged).
- A pitfall met on the way, worth knowing: `m1-run.sh` rsyncs with `-a` (mtimes kept), so a source edited while a
  remote build of the same tree is between its rsync and its compile can be taken as fresh by cargo on the next run
  (its fingerprint is newer than the edit's mtime). The first Vite build here shipped a client without point 4's bar
  for that reason; `touch` on the edited file and a rebuild fixed it. The measures above are of the rebuilt client.

## 3. `create.mjs`'s undo to the end of a blocking one-way problem (no change needed)

`create.mjs --client ts --shots 3,edit --sizes 1920x1080 --edit-sizes 1920x1080 --renderers webgpu --code
country-lrstm-c6i15w` (FIX-P4-A's run-2 world). The session ended with a blocking problem and the new path ran to
completion:

```
create: webgpu edit: 12 edits, 270 lots, 37 roads; problems: 1 blocking (One-way streets leave 2 homes unreachable), 2 warnings
create: webgpu edit: "One-way streets leave 2 homes unreachable" (12 edits, 37 roads): the last edit undone
create: webgpu edit: "One-way streets leave 12 homes unreachable" (11 edits, 36 roads): the last edit undone
… 10, 9, 8, 7, 6 edits …
create: webgpu: back to step 2 and on again: the town kept with its 5 edits
```

Seven undos, the problem gone at 5 edits, the way back to step 2 and on again tried and the town kept. The run's 2
faults are the world's, as in the P4 check: "no spot on screen where a village's civic place may go" and "nowhere on
screen for a village" (0 village sites on this land). The tool needed no fix. (The first try ended at once with
Playwright's "Execution context was destroyed": the fresh worktree's Vite dev server reloaded the page while
optimising its dependencies; the second try ran.)

## 4. The stream pill's progress bar (2aac18128)

`over::stream` draws the TS's `.bar`: a 1 px track 12 px in from the pill's sides and 3 px above its foot,
`rgba(255,255,255,0.18)`, clipped, with a `#8fb7ff` fill as wide as the percent. Test
`the_stream_pill_draws_how_much_is_in_as_a_bar_under_it` (client-ui) checks the track's place and the fill's share.

TS/RS pair, built sites (the Vite build's `/` for the TS, `cargo site --bench` for the RS) served by a one-off static
server with model files held 150 ms so the stream is caught part-way, Chromium WebGPU, 1280x800 at 2x:
`bench-results/small-1/pair.png` (git-ignored; `ts3.png`, `s3.png` the whole frames). TS 32 %, RS 34 %: the same
pill, the bar's track and fill in the same place, length and colours by eye. No console errors on either.

- Differs: the TS eases the fill's growth (`transition: transform var(--slow)`); the kit has no width transition, so
  the RS fill steps with each file in (one file is under 0.2 % of the plan, so it reads as smooth). Not worth a
  layout transition for this.

## Checks

| Check | Result |
|---|---|
| `cargo test -p client-ui` (M1) | 84 passed, 1 ignored (as before) |
| `cargo clippy -p client-ui --all-targets -D warnings`; `-p client-ui -p client --target wasm32-unknown-unknown -D warnings` | clean |
| `cargo client-loader`, `--bench`, `--dev --bench`, `cargo site --bench` (wasm32 builds) | built |
| `rs-fit.mjs` (Vite dev, `--dev --bench` build) | **46/46** |
| `rs-sw.mjs` on the Vite build (Chromium) | 13/13 |
| Chrome WebGPU | the pill with its bar on the menu of `cargo site --bench` and of the Vite build; no console errors |

`cargo fmt --check -p client-ui` reports lines outside this change (the pending `cargo fmt` pass of next-steps.md);
the added code follows the file's layout.

## Open points

- The Vite build's bar check was on the Vite build before the rebuild (no bar, see point 2's pitfall); the bar was
  checked on the rebuilt client through `cargo site --bench`. The `rustClient` change itself does not touch the
  client's bytes.
- The fill is not eased (point 4).
