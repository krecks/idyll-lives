# W0-M: merge and review of wave 0 (branch `w0/merge`)

## Built
- `cargo clippy --lib --tests -- -D warnings` is clean on client-{base,worldgen,scene,media,logic}; tests pass (108 + 99 + 80 + 212 + 127, plus the new facade test); `cargo build --target wasm32-unknown-unknown` of the five builds.
- Real fixes (no behaviour change): iterator forms in worldgen `land.rs`, `land_brush.rs` (`?`), a type-complexity annotation dropped in `uses.rs`; `if let` chain in scene `gltf_accessors.rs`, loop counter in `land_bake.rs`, collapsed ifs, `is_multiple_of`, `const` asserts (`focus.rs` test), an `int_plus_one` and a literal cast.
- scene `lib.rs` allows five style lints crate-wide on purpose: `manual_clamp` and `neg_cmp_op_on_partial_ord` (clamp and `!(a < b)` differ from the TS's `Math.min/max` and negated compares on NaN, so rewriting would change behaviour), `needless_range_loop`, `too_many_arguments`, `manual_range_contains`. `oneway.rs` has one local allow (`e` picks an end).
- Unused dependency removed: `libm` in client-logic. Others checked by grep (no cargo-udeps here): all remaining are used. `sim-core` in base is optional (`test-support`).
- `client_worldgen::roads` facade: glob re-exports of `roads_basics/shapes/index/query` (no name clashes) under the TS's `roads` name, with a test.
- A tracked sed backup `contact_shadow.rs-E` deleted.

## Follow-ups of section 10 checked
F-1 (UseKind in client-base, re-exported by worldgen `uses`), F-4 (`js::to_fixed`, `group_en_us`, `stringify`, `Option<Option<T>>` deserializer), F-6 (regex-lite in `talk_clean`) are already in. F-7: `MeshArrays` doc now says it is replaced by transferred buffers in A-03 (kept for the wire tests). F-2, F-3 (sim-core dev-dependency in worldgen/scene/media/logic and a `test-content` feature) not done: the tests use `client_base::testing` with `test-support` instead, which works; revisit if G-01 wants sim-core in the other crates.

## Differences from the TS
The list is the 58 `// not ported:` comments in `crates/client/*/src` (`grep -rn "not ported" crates/client/*/src`): mostly TS tests that need a module from a later package (tag ranks, land baking, game/roads users, bridge) or browser-only code (`watchPixelRatio`, `RendererDebugHooks`, `webglMsaaSamples`). Goldens are bit-exact only on pmath/plain arithmetic, within ulps elsewhere (F-5).
Allowed copies of sim-core rules (kept until G-01): `content_index` (character modifiers), `protocol_command`, `format` (relationship thresholds).

## Open points
- WebGL: `settings.rs` still reads and writes `renderer: "webgl"` (a saved value, kept byte-for-byte so old saves round-trip). Owner decision needed whether it is dropped from the type (a migration then) or stays as an ignored value.
- Not run: browser checks (nothing in this row draws); `cargo test` of the whole workspace.
