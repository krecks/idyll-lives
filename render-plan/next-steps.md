# Next steps (written when a workflow ends; nothing here starts without the owner's go)

## After SW-CRATE (merged 2026-11-30, de838b187)
- RUST-PLAN.md 1.4 still says client-shell holds `sw_main`; it is now in `crates/client/sw` (`client-sw`). Update the plan text.
- Optional: shrink the worker module (19.4 KB gzip: wasm-bindgen-futures, allocator, closures).
- Hard reload outside Chromium and a Safari run stay unchecked (no driver for it here); fold into T-06's browser pass.
