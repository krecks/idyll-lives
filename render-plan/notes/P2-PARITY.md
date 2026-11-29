# P2-PARITY The village against the TS client

Branch `p2/parity` (worktree `idyll-lives-worktrees/p2-parity`), on `feat/render-rs` 6052561c0 (every P2 package
merged: R-15 and R-18 since this package's first round). Not a plan row. The report with the numbers per pose, each
remaining difference and the GPU table is `render-plan/p2-parity.md`; pictures and bench files (git-ignored) in
`bench-results/p2-parity/`.

**Result: partial.** 24 of 27 pictures are inside the agreed difference (23 on `feat/render-rs` before this round,
18 before R-15 and R-18). Outside: the town view by day at 400 and 900 m (8.3 %, 7.1 %, 12.6 % of pixels over 8), by
the far woods' cards texel by texel. The GPU budget is not met: 3.03 / 3.21 / 4.3 ms (day / night / wide) against
2.4 / 2.7 / 2.6. Traffic lights, birds and the menus' town are not drawn.

## What was built (second round)

- **The pre-pass without the land, the lawn and the plants** (`lot.rs`: its rows the opaque, cut-out and house
  kinds; no ground phase, no lawn draw): the TS's `withoutContact`. A fence's foot now shades as the TS's; the
  pre-pass is shorter (0.31 → 0.24 ms in the play view). R-10's open point 7.
- **The other lots' gates** (`street.rs` `fences_planned`, `town_gates`; `LotOnGpu.gates`): planned shut on the
  street's levels, a region of their own, cut by 32 m square. `shortcut:` none swings.
- **The viewed lot's hedges at one scale** (`street.rs` `lot_fences`).
- **The far residents as the town view's movers** (`lot_view/residents.rs` `Life::far_people`, wired in
  `lot_view.rs`): `updateTownMovers`'s people and their bikes. `shortcut:` grey where the look is drawn from a seed.
- **The bench's freeze stops the simulation** (`frame.rs` `Renderer::frozen`, `lot_view.rs`: `SetSpeed` 0).
- **Cards by a model's copies in a square** (`plants.rs` `Cell`, `frame` takes the eye): the TS's `woodsCells` rule
  (the box round the copies: its middle less its reach across `SWITCH` m from the eye; only models drawn square by
  square have cards, `SPLIT_TRIANGLES`). The LOD chain between tree, empty mesh and card is gone: a card is a
  hidden instance beside its tree. `lot::mesh_triangles` counts a template's heaviest material.
- **A street model's far version only when it is drawn group by group** (`street.rs` `regroup`, `OnGpu.grouped`):
  the TS's `farWanted`, chosen again as groups stream.
- **Rides on other lots drawn by the street** (`lot_view/street.rs` `look`: one line). `shortcut:` at home while
  ridden, the model's own colours.
- **Contact shadows in the haze, pulled towards the eye by their slope** (`overlay.wgsl`).
- First round (in `feat/render-rs` since 33b3fd06b): cut-outs by sample mask, the reflection occluded as
  PlayCanvas does, `vary` through a pack's override, the bench's settle, a group's big meshes by 32 m square.

## Shared code touched (for the merger)

`lot.rs` (the pre-pass' rows and draw; `mesh_triangles`), `wgsl/overlay.wgsl` (contact shadows), `frame.rs`
(`frozen`), `street.rs` (R-17's: gates, hedges, `regroup`), `plants.rs` and `plants/tests.rs` (R-15's: cells in
place of the chain; `set_template` takes the scene, `frame` the eye), `app/src/main_loop/lot_view.rs`,
`lot_view/residents.rs`, `lot_view/street.rs`. `feat/render-rs` merged in without conflict (a fast-forward).

## Measures

- **Pictures**: `p2-parity.md`'s table. `sky-day` 5.2 % → 3.5 % (inside), `play-day` 4.0 → 2.5, `ref-8` 2.2 → 1.3,
  `town-home-400-day` 9.5 → 8.3, `town-centre-400-day` 8.1 → 7.1. Every pair looked at on its sheet; the kerb, the
  hedge, the fences' feet, the cards and the trees enlarged, in the albedo and normals views too.
- **GPU of what was added** (Medium, full clock, release build, own time by pass, `gpu-final*`): the pre-pass
  0.24 ms in the play view (was 0.31), 0.58 wide; the gates and rides are in the street's draws (wide: pre-pass
  +0.08, main +0.16 with the full models the TS's rule brings back; not above the sessions' drift in the play
  view); the far residents and the cells are CPU only (a loop over the cells a frame, writes on a change). The
  frame: 3.03 / 3.21 / 4.38 against 2.4 / 2.7 / 2.6. The town view at 783 m on High: 8.47 ms (R-15: 11.65; the
  plan's 9 ms met, its 250 batches not: 2,761 draws).
- Tests: `cargo test -p client-render` (210 lib and the rest pass; new:
  `only_a_model_drawn_group_by_group_has_its_far_version_far_off`,
  `a_templates_heaviest_mesh_is_a_materials_triangles`; `placed_in_a_lot_and_hidden_by_square` and
  `a_far_oak_is_drawn_as_its_card` now hold the cells' rule), `cargo test -p client --features bench`; clippy
  `-D warnings` on `client-render` (native, all targets) and `client-render` + `client` (wasm32, with and without
  `bench`); `cargo client-loader --bench` builds the wasm. No TS test is assigned to this package (`tests.md`).

## Different from the task

1. **Three poses stay outside** and cannot be met by a fix here: the cards need the TS's bake (a GPU bake with the
   lot's pipelines, or T-04's offline tool). What was tried is in `p2-parity.md`.
2. **The budget is not met**; no small cut was found (the cull's off views cost nothing measurable). The rides,
   gates and full models of few copies cost what the TS's cost.
3. **Signals, birds, the menus' town, highlights, ghosts were not built**: each is R-18's remaining work, listed.
4. Rides are the street's things, not `parkedRides.ts`'s port.
5. Only Medium, Soft, `nosims` was compared against the TS.

## Open points

- The cards' bake (above); a near-woods model's leaf cards are baked as whole quads (none in the village).
- The dark line along road edges in the town view (TS blue-grey; black in the albedo view), the kerb top's strip,
  the siding's and roofs' relief close up: not found.
- The viewed lot's house whole from the town view; its windows' glow by its rooms' light at night.
- `Seeded` looks (grey figures), gates swinging, rides ridden: P3's session.
- Budget levers: the blades in compute, the land's shader, the street's models far by the eye.
- `tools/bench/rs-hooks.mjs` fails two checks, as it did on `feat/render-rs` before this round: "hour, freeze and
  settle" takes 5.9 s against its 5 s (6.2 s before), and two `run(60)` give different hashes (the simulation is
  not stepped by the bench yet, G-01). With the freeze stopping the simulation the run's settle is steady after
  about 200 frames; before, it ran to its limit of 2,000.
- `regroup` counts the groups planned; the TS counts the chunks drawn at each `instances` call: the same once the
  street has streamed in, not checked while it streams.

## How to check again

```
cargo test -p client-render --lib -- plants street
cargo client-loader --bench      # web/: vite --port P; web/.assets/out served with CORS on port Q
bun tools/bench/render.mjs --url http://localhost:P --client rs --shots <rs> --scene village --poses <the 27 of p2-parity.md> --presets medium --headless --diags nosims --extra 'look=soft&opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets medium --scenarios orbit-day,orbit-night,wide --scene village --throughput --warmup 12 --runs 2 --extra 'thread=main&opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets high --scenarios wide --scene village --throughput --runs 2 --diags none,noimpostors --extra 'thread=main&radius=783&opt=http://localhost:Q/'
```
