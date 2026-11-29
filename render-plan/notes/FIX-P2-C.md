# FIX-P2-C The far woods' cards baked on the GPU, as the TS bakes them

Branch `p2fix/tree-cards` (worktree `idyll-lives-worktrees/p2fix-tree-cards`), on `feat/render-rs` 0de50968f. Not a
plan row: `render-plan/p2-parity.md`'s "Woods: no" (the cards in the town view by day, five poses outside the agreed
difference). Pictures and bench files (git-ignored) in `bench-results/fix-p2-c/`: `ts-p2` (the milestone check's TS
pictures: the same TS code), `rs-before` (the milestone check's RS pictures), `rs-all` (36 poses, first build),
`rs-final` (the town poses, last build), `rs-lowhigh`, `normals-*`, `crop-*.png` (TS | now | before), `diff-*.png`, `t783-*`, `play-*`.

**Result: accepted.** The five poses are inside the agreed difference (mean ≤ 2 of 255, ≤ 5 % of pixels over 8),
and so is every other pose of the milestone's 36 but `town-day` (the overview, not built: not this package's).

| pose | before (0de50968f) | now | inside |
|---|---|---|---|
| `town-centre-400-day` | 1.62, 6.7 % | 0.99, 2.9 % | **yes** |
| `town-home-400-day` | 1.89, 8.3 % | 0.98, 2.7 % | **yes** |
| `town-centre-783-day` | 2.42, 11.7 % | 1.02 to 1.06, 2.9 to 3.1 % | **yes** |
| `town-centre-783-dusk` | 1.18, 5.2 % | 0.55 to 0.57, 1.8 to 1.9 % | **yes** |
| `town-centre-900-day` | 2.52, 12.5 % | 1.00 to 1.03, 2.9 to 3.1 % | **yes** |
| `town-centre-400-dusk` / `-night` | 0.88, 2.7 % / 0.68, 1.7 % | 0.59, 1.6 % / 0.46, 0.9 % | yes |
| `town-centre-783-night` | 0.99, 3.4 % | 0.50 to 0.53, 1.2 to 1.3 % | yes |
| `town-home-400-night` | 0.71, 1.8 % | 0.39, 0.7 % | yes |
| the 150 m poses and the 23 play, street, sky and water poses | | the same to the digit | yes |

Medium, 1920 × 1080, Soft, `nosims`, village, Chromium 1248 headless, M3 Pro, release bench build; the numbers are
the milestone check's script's (`metric.py`: mean of the absolute difference over every channel; pixels whose
largest channel difference is over 8) against the milestone check's TS pictures (not taken again: the TS code is
the same). Shot four times (three builds: all 36 poses once, the town poses each time): the 783 m and 900 m poses
move by 0.04 and 0.2 % between runs, the others not at all.
35 of 36 poses inside (the milestone check: 29). On High the 783 m picture is Medium's (mean 0.05, 0.2 % over 8);
on Low the cards are drawn too (looked at; no TS picture taken).

By eye (`crop-town-centre-783-day.png`, `crop-town-home-400-day.png`, the difference masks): the woods are the TS's
crown for crown, in its tones; what still differs in those pictures is the roads' kerb lines and a few lots (known,
`p2-parity.md`), nothing in the woods.

## What was built

- **The bake on the GPU with the plants' own rows** (`plants/bake.rs`, new; the port of `impostors.ts` `bake`): a
  tree's template drawn by `wgsl/wind.wgsl`'s `trunk`, `foliage` and `leaves` in a new **`bake` pass** of the
  pipeline table (`Pass::Bake`: the main pass' module, `rgba8unorm`, one sample, as the TS's target; 3 pipelines
  more a set, made with the rest behind the cover) from 8 sides at 2 heights, orthographically from 120 m, a 128²
  tile each of one 1024² target in four bands: base colour by day, by night, normals, surface. Outside the frame's
  passes: the lot's vertex buffers, material rows and maps group; an instance (the origin, so the leaves' tint is the
  hash's 0), a visible list and 64 frame blocks of its own (still, no veil, `frame.look.z` the output, encoded).
  Read back (`mapAsync`), framed again to the tree as the pictures show it (`fit`), read back again.
- **The surface output** (`Output::Surface`, `frame.look.z` 3; today's `GAME_DIAG_SURFACE`): occlusion, glossiness
  and the leaf's share of its plant's tint, in the plants' rows only (`surface.wgsl` under `WIND`; the share rides
  in `tint.a` from the vertex stage, worked out only in that mode: two branches on a uniform, nothing else).
- **`plants/cards.rs` rewritten** as the port of what the TS does with the pixels: `loose`, `fit`, `compose`
  (the normals across each tile's view), `bleed` (4 texels, within a tile), and the **mipmaps as the GPU makes
  the TS's** (each level from the one before, a texel the mean of four; a colour's decoded first, sRGB's own
  curve). The CPU rasteriser, the per-vertex tint, the maps' means and the BC7 encoder are gone (the file 586 → 294 lines).
- **The cards' pictures in an array of their own** (`card_maps`, group 2 binding 10; sampler binding 11):
  `rgba8unorm-srgb`, 1024 × 256, four layers a model (day, night, normals, surface: `materials[..].layers.x` the
  first), every level; the sampler linear, **the nearer mipmap**, clamped, no anisotropy: the TS's four textures
  exactly. The normals and the surface are stored sRGB-encoded so that every layer is filtered after decoding
  through one view (the TS filters its colours decoded, by the hardware).
- **`impostor.wgsl`**: reads `card_maps` (no `pow 2.2` after filtering any more), and by day does not read the
  night's picture at all (a branch on the daylight uniform: 12 reads a pixel for 16).
- **`Plants`**: `reserve_cards` (before the lot: a material slot of its own a model, `mat::CARD`, and its place
  among the scene's cards), `start_bake` (after `attach`), `bake` (a step a frame: a drawing, a read-back, or one
  picture composed and uploaded), `baking`. A cell shows its cards only once its model's card is in
  (`CardModel::baked`): until then its trees, as the TS.

Why the earlier cards were outside the line (each found by reading the TS, each now the TS's): the outline was a
2 × supersampled cover, not the pixel centres'; the framing came from the vertices, not from the drawn pixels; the
colours were decoded by `pow 2.2` after filtering where the TS's are sRGB textures decoded by the hardware before
it (the "4 of 255 darker and more contrasty" of `p2-parity.md`: sRGB's curve against 2.2 in the dark tones); the
mipmaps were weighted by opacity and read trilinearly with the maps' anisotropic sampler where the TS's are plain
means read at the nearer level; BC7 with one mode; the normals from the vertices, turned to the eye.

## Shared code touched (smallest changes, for the merger)

- `build.rs`, `pipelines.rs`: the `bake` pass (`PASSES`, `Pass::Bake`: format, one sample, not in the first set);
  `Layouts::scene[2]` two bindings more (10: a float 2D array, 11: a filtering sampler).
  **The ground's layout now has 16 sampled textures in its fragment stage: WebGPU's limit. The next texture of
  group 2 needs one freed.**
- `wgsl/lib/bind.wgsl` (a comment: 10 and 11 are declared by `impostor.wgsl` alone, so no other module's text
  grows), `wgsl/surface.wgsl` (the surface output under `WIND`, the share in `tint.a` under `LEAVES`),
  `wgsl/lib/plants.wgsl` (`leaf_share`, out of `leaf_tinted`), `wgsl/wind.wgsl` (`bake` in the three rows' passes),
  `units.rs` (`Output::Surface`).
- `lot.rs`: `mat::CARD`; `MapParts` binds the cards' view and sampler; `Lot::new` makes the array
  (`plants::bake::array`) and gives each card's row its first layer; `Lot::cards`, `Lot::own`, `maps_group`
  `pub(crate)`; the array's bytes counted in `Lot::bytes.1`.
- `tests/{lit,outdoor,town}.rs`: their hand-made maps groups bind a stand-in for 10 and 11.
- `app/.../lot_view.rs`: the CPU bake's loop replaced by `reserve_cards`; `start_bake` after `attach`; a `bake` step
  a frame while cards are baking; the bench's `busy` waits for them (so a shot is never taken with trees where the
  cards will be).

## Tests

`cargo test -p client-render`: 210 lib tests and the integration binaries pass; clippy `-D warnings` clean on
`client-render` (native, all targets) and `client-render` + `client` (wasm32, `bench`); `cargo client-loader
--bench` builds. New or changed in `plants/tests.rs`:

- `the_pictures_are_made_as_the_ts_makes_them`: `fit`, `compose` (colour and normals) and `bleed` against
  `impostors.ts`'s own functions (goldens by `cd web && bun`: the file's functions transpiled and run on a 1024²
  input a hash makes in both; each output's FNV-1a hash and five texels). No TS test exists for the impostors and
  `tests.md` assigns none.
- `the_mipmaps_are_averaged_as_the_gpu_averages_them`: sRGB round trip of every byte, the colour's mean decoded
  (188 for half black, half white), the plain mean, the data layers' encoding.
- `an_oaks_card_is_baked_on_the_gpu` (this machine's GPU): two drawings, the second framed to the crown; every
  tile of every band drawn, clear at its corners; day green, night another colour, the surface's values.
- `a_far_oak_is_drawn_as_its_card`: now through `reserve_cards`, `start_bake` and `bake`: the card covers about
  the tree's pixels. `placed_in_a_lot_and_hidden_by_square`: a card's slot is its own; an unbaked model keeps its
  trees in the town view.
- Gone with their code: the CPU pictures', the BC7 blocks' and the CPU tint's tests.

Chrome's WebGPU (Chromium 1248 headless, M3 Pro): the bake's pipelines, pass, read-back and uploads run with no
message on the console (the shots' and the bench's logs; `check-pipelines.mjs`: 125 pipelines on Medium, 3 of them the bake's, every module without a message, none made in play; cold 411 ms, warm 44 ms).

## Measures

Other agents' benches shared the machine the whole session (load 8 to 23): only runs whose `compute` and `present`
stamps were at their floor (0.44 to 0.50, 0.12) are taken as quiet.

- **GPU, the town view at 783 m, High** (`render.mjs --client rs --throughput --scenarios wide --presets high`,
  `thread=main&radius=783`; the base build `feat/render-rs` 0de50968f and this one in turn, one page each, 8 s;
  `t783-*`): quiet runs, `main` own: base **7.94, 7.99**; this package **8.18, 8.22, 8.25**: **+0.25 ms (+3 %)**;
  the frame 8.68 to 8.93 → 8.78 to 8.92 (the plan's ≤ 9 ms at 783 m holds, the margin is thin as it was). The other 31 runs
  were disturbed (main 8.4 to 19 on either build, no order between them). **Where the 0.25 ms goes was not found**:
  the card's fragment reads less than before (12 bilinear reads a pixel by day for 16 trilinear ones through the
  maps' anisotropic sampler), the cards cover a little less of the picture than before (the normals view: 32.8 %
  of the picture not the ground's normal against 33.4 %; the trees themselves 31.9 %), and with `noimpostors` the two
  builds draw the trees alike (so not the plants' rows' new branches). Left: the four level-0 reads of the normals
  from `rgba8` (4 bytes a texel where BC7 had 1), which the TS does too.
- **GPU, the play views** (Medium, `orbit-day`, `wide`; one alternation, both disturbed): main 2.19 / 3.09 (base)
  and 1.99 / 2.86 (this package): no cost seen, as expected (no card is drawn out of the town view; the plants'
  rows gained one branch on a uniform in each stage).
- **By night and by day one colour picture is read, not two**: 12 reads a card pixel for 16 (dusk and dawn 16). The
  pictures are the same to the digit with and without it (`town-*-night`, `-day`).
- **CPU at load**: the 9 cards' bake takes **220 to 268 ms** of the client thread in all (the CPU bake it replaces:
  1,090 ms), in about 54 steps over about a second of frames; the longest step 11 to 17 ms (a picture composed,
  bled, its levels made and uploaded; or a drawing's 4 MB taken and fitted). Per frame after that: nothing (a
  `baked` flag read a cell).
- **GPU memory**: the cards' array 50.3 MB (36 layers of 1024 × 256 `rgba8unorm-srgb` with levels) for 12.6 MB of
  BC7 layers before: **+37.7 MB**, the TS's own figure. While baking: a 1024² `rgba8` target, its depth and a
  4 MB staging buffer (12 MB), freed with the last card.
- **wasm**: `client-*.wasm` (bench build) 11,129,608 → 11,142,990 bytes (**+13.4 KB, +0.12 %**; gzip 3,818,667 →
  3,823,449, +4.8 KB): the bake's draw and state machine in, the rasteriser and the BC7 encoder out. (With the
  cards' two bindings declared in `lib/bind.wgsl` it was +31 KB: every scene module's text carried them.)
- **Pipelines**: 122 → 125 on Medium (the three `bake` rows); cold 411 ms, warm 44 ms for the set (H-06: 653 / 37
  for 111 on another day).

## Different from the plan

1. **Baked at run time, read back**, not offline (OD-8, T-04's tool was never written) and not "with compute, no
   readback": the TS's own way (its pictures are made by this GPU from the game's shaders; an offline bake would
   ship 50 MB or a lossy copy, and a compute-only compose would need the fit's reduce, the bleed and the sRGB
   mipmaps as passes). Cheaper at load than the CPU bake it replaces (below).
2. **No dither crossfade.** The TS has none (a hard switch a square at 250 m), parity is against it, and a crossfade
   needs a discard in the foliage rows (near trees lose hidden-surface removal on Apple's GPUs). Not built.
3. **Uncompressed pictures in an array of their own**, not BC7 layers of the big map array (H-06's contract: one
   layer, four bands): the TS's formats, filtering and mipmaps, at the TS's memory.
4. A full model's leaf cards (cut-out) are now drawn by the `leaves` row with its alpha test, not as whole quads
   (R-15's open point); the village has no such card to show it.

## Open points

- **GPU memory +38 MB**: 9 cards × 4 layers × 1024 × 256 RGBA8 with levels = 50.3 MB (the TS's own; the BC7
  layers were 12.6 MB). A good BC7 encoder (more modes than one) could bring it back at some difference; not tried.
- **The lot built again bakes again** (a roam to another lot: 0.2 s of steps over about a second, 50 MB allocated
  again while the old lot goes). The cards could be handed from lot to lot as the sun map is (`Lot::into_parts`).
- The bake runs in the first frames after the lot shows (the TS bakes in its warm-up, behind the cover): the
  longest step is 11 to 17 ms of the client thread. The cover does not wait for it; the bench's settle does.
- A tree part on a finish that is not a plant's (`Kind::Opaque`, `Cutout`) is left out of its card (`shortcut:` in
  `bake.rs`; no tree model has one).
- `render-plan/p2-parity.md` still says "Woods: no"; the milestone's table is the main session's to update.
- Not checked: Firefox, Safari; Low and High against the TS (no TS pictures taken; RS pictures looked at, below);
  the veil's sinking of a card (menus' town); a lost device during the read-back (the model then keeps its trees).

## How to check again

```sh
cargo test -p client-render --lib plants          # incl. the GPU bake and the TS goldens
cargo assets && cargo client-loader --bench       # web/: vite --port 5530; web/.assets/out served with CORS on 5531
bun tools/bench/render.mjs --url http://localhost:5530 --client rs --shots $S/rs --scene village --poses town-centre-400-day,town-home-400-day,town-centre-783-day,town-centre-783-dusk,town-centre-900-day --presets medium --headless --diags nosims --extra 'look=soft&opt=http://localhost:5531/'
bun tools/bench/render.mjs --prod --assets prod --client ts --shots $S/ts --scene village --poses <same> --presets medium --backends webgpu --headless --diags nosims --extra look=soft
python3 bench-results/fix-p2-c/metric.py $S/ts $S/rs   # mean of 255, % of pixels over 8 (the milestone check's script)
```
The goldens: `impostors.ts`'s `fit`, `compose`, `bleed` are not exported; cut the file from `function fit(` on, with
its `IMPOSTOR`, `MARGIN`, `BLEED`, `ROWS`, `PASSES` lines, through `Bun.Transpiler`, and run it on
`plants/tests.rs` `golden_pixels`' input.
