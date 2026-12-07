# X-03 clean-room specs

Every piece of code ported from Babylon.js (Apache-2.0) is stubbed on this branch; these files say what the new
code must do. Write it from them, from the recorded output oracles named below, and from the published
methods they name (textbooks, papers, standards). This folder goes at the end of X-03.

## Rules for the implementer

- Read only: these specs, the stubbed files as they are on `x/clean-room`, the rest of the game's code, the
  output oracles (`crates/client/scene/tests/golden/babylon/*.json`, `*.snap`, `crates/client/scene/tests/golden/misc.json`,
  the committed `.pcenv`/`.sky`), and published sources (papers, standards, the methods' original authors).
- Do not read: Babylon.js's sources or docs' code; the stubbed items in git history (any commit before the X-03
  stub commit, `git log -p`/`git show`/`git blame` of the stubbed files), other worktrees or checkouts
  (`../x-remove`, the main checkout), PR diffs, `render-plan/`, the deleted TS (`web/src/render/shared/*.ts`).
- A stub is `todo!("X-03 clean-room: see clean-room/spec/<area>.md")` (Rust) or a body marked
  `// X-03 clean-room stub` (WGSL). `git grep -n "X-03 clean-room"` lists them all; when it finds nothing outside
  this folder, the code is done.
- Keep every signature, type, uniform layout and the callers as they are unless the spec says the inside is free.
- Builds and tests on this Mac with `M1_RUN=local` (or through `../idyll-lives-worktrees/m1-run.sh`), `cargo nextest`.

## Order (cheapest first; the orbit camera last: the owner judges its feel in play)

| # | Area | Spec | Stubbed items | Checks (commands) | Outputs: identical or re-taken |
|---|---|---|---|---|---|
| 1 | Matrices, quaternions | [math.md](math.md) | `client-scene` `math.rs`: `identity`, `translation`, `scaling`, `rotation_x/y/z`, `quat_yaw_pitch_roll`, `quat_from_euler`, `quat_axis_angle`, `compose`, `multiply`, `invert`, `transform_point`, `transform_normal`, `to_linear` | `cargo nextest run -p client-scene -E 'test(/math::/)'`, then all of `-p client-scene` (everything is built on it) | identical (oracle `math.json`; downstream goldens unchanged; an f32 last-bit flip may relax a bit-exact compare to 1 ulp, never a re-take) |
| 2 | Image processing (uniforms + post shader) | [image-processing.md](image-processing.md) | `image_processing.rs`: `curve_uniforms`, `vignette_uniforms` (+ the private helpers removed); `post.wgsl`: `aces_fitted`, `image_processing`; the CPU model block in `client-render` `tests/lit.rs` `the_stand_in_lot_is_lit` | `cargo nextest run -p client-scene -E 'test(/image_processing/)'`; `cargo nextest run -p client-render --test lit`; `cargo nextest run -p client-render --lib -E 'test(every_wgsl_file_and_module_validates)'` | identical (oracle `imageProcessing.json` at 1e-6; picture within 2/255) |
| 3 | Fog (haze factor) | [fog.md](fog.md) | `fog.wgsl` `fog_left` | `cargo nextest run -p client-render --test lit --test outdoor` | identical |
| 4 | FXAA (Low) | [fxaa.md](fxaa.md) | `post/fxaa.wgsl` `fs` (+ its constants, `FxaaLuma`) | WGSL validation as in 2; look check of the Low preset | may change slightly on edges: re-take the Low shots, look check |
| 5 | Lamp spot cone, sun-map edge fade | [lights.md](lights.md) | `rooms.wgsl` `lamp_spot` (no-inner-cone branch, `CONE_EDGE`); `lit.wgsl` `sun_shadow`'s `fade`; the CPU model branch in `tests/rooms.rs` `the_lamps_fall_off_and_keep_to_their_rooms_as_tuned` | `cargo nextest run -p client-render --test rooms --test lit`; `-p client-render` | identical |
| 6 | Sky lighting (`cargo envconv`) | [envconv.md](envconv.md) | `ll-tools` `envconv.rs`: `panorama_to_cube`, `cube_polynomial`, `babylon_irradiance` (helpers `js_round`, `basis_constants` deleted); test `babylon_irradiance_is_its_harmonics` removed | `cargo nextest run -p ll-tools envconv` (needs the HDRI in `web/.assets/env/`; `cargo envconv` downloads it) | `.pcenv` + `.sky` re-generated (`cargo envconv`): harmonics shift ~5e-5 (exact fractions), accept within 2e-4; faces identical or ≥ 99.9 % of texels; no look re-take |
| 7 | Build-mode particles | [particles.md](particles.md) | `build_fx.rs`: `animation_ratio`, `ParticleSim::{new, emit, alive, step}` (its private fields, `create`, `random_range`, `size_at` and the unused layout constants deleted); test `particles_match_babylon_frame_for_frame` + `tests/golden/babylon/buildFx.json` removed | `cargo nextest run -p client-scene build_fx`; `cargo check -p client-render --target wasm32-unknown-unknown` | `buildFx.snap` (rings/pop) identical; the particles may differ number for number (any uniform random order): look check of sparkles/dust in buy mode |
| 8 | Primitive mesh builders | [model-parts.md](model-parts.md) | `model_parts_a.rs`: `transform_arrays`, `flip_faces`, `compute_normals`, `cylinder_data`, `sphere_data`, `torus_data`, `capsule_ring`, `capsule_data`, `ico_sphere_data`, `normalize3`, `determinant` (`merge_data` deleted, unused); `model_parts_b.rs`: `hex_color` | `cargo nextest run -p client-scene -E 'test(/model_parts\|sky_map/)'`; `-p client-render`; ignored `sampled_models_read_as_the_ts_loader_reads_them` | identical (oracle `modelParts.json`, indices exact; the sky dome grid is read by row/column). Fallback in the spec if the vertex order cannot be matched: invariants + owner's look check |
| 9 | Rig matrix helpers | [rig.md](rig.md) | `characters/rig.rs`: `rotation_of`, `bind_y` (`cofactors` deleted) | `cargo nextest run -p client-scene -E 'test(/rig_helpers_equal_the_ts\|babylon_matrix_maths_the_residents_code_uses\|blend/)'`, then all of `-p client-scene` | identical (oracles `misc.json`, `residents.json`; fallback: loosen to 1e-6, no re-take) |
| 10 | Birds' part rotation | [birds.md](birds.md) | `birds.rs` `rotation_yaw_pitch_roll` | `cargo nextest run -p client-scene -E 'test(/birds/)'` | identical (oracle `birds.json`, bit for bit; ≤ 2e-7 tolerance only if the new math differs in the last ulp) |
| 11 | Orbit camera | [orbit.md](orbit.md) | `orbit.rs`: `Movement`'s methods (`Movement::new` with its start values kept), `key_interaction`, `inertial_*` getters/setters, `pointer_move`, `key_event`, `step`, `rotate_and_zoom`, `pan`, `wheel`, `wheel_zoom`, `check_keys`, `small` | `cargo nextest run -p client-scene -E 'test(/orbit\|town_camera\|camera::play\|camera_rig/)'`; `cargo nextest run -p client` | the spec's vectors (1e-9, settle ≤ 1e-3); then the **owner judges the feel in play** (drag, wheel, keys, inertia at 30/60/120 fps) |

Birds (10) is one function that reduces to `math` (1): it can go right after 1.

## At the end (after every area passes)

```
git grep -n "X-03 clean-room" -- ':!clean-room'          # nothing left
cargo check --workspace --all-targets
cargo check -p client --target wasm32-unknown-unknown       # the client crates on wasm
cargo nextest run -p client-scene -p client-render -p ll-tools -p client
cargo clippy --workspace --all-targets
```

Then (RUST-PLAN.md X-03): remove `BABYLON_PORTED` and its test (`crates/tools/src/licenses.rs`; that test fails
on this branch already, since the headers are gone), `crates/tools/texts/Babylon.js-LICENSE` and `-NOTICE` and
their place in `THIRD-PARTY-LICENSES.txt`, the Babylon line in the Credits (`crates/client/ui/src/screens/shell/credits.rs`),
the oracle folder's name and the remaining "Babylon"/"the original's" wording in comments and test names
(`git grep -i babylon`); re-take only the outputs listed above; delete `clean-room/`.
