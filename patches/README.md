# Carried patches

`wgpu/` is wgpu 30.0.1 as published on crates.io (upstream commit 40f4a34e), with one small patch on top
(OD-3), taken in through `[patch.crates-io]` in the workspace's `Cargo.toml`:

- `Device::create_render_pipeline_async` and `Device::create_compute_pipeline_async`: on the web backend
  through `createRenderPipelineAsync` / `createComputePipelineAsync`, so pipelines compile in parallel off
  the thread; other backends make them at once. A rejected pipeline is made again synchronously, so its
  error reaches the error scopes and the uncaptured-error handler as a synchronous one's does.
  (`src/dispatch.rs`, `src/api/device.rs`, `src/backend/webgpu.rs`.)
- `Features::SUBGROUP` maps to WebGPU's `"subgroups"` in the web backend's feature map.

The patch is the commit after the vendored copy (`git log -- patches/wgpu`). At a wgpu bump: copy the new
crate from `~/.cargo/registry/src/*/wgpu-<version>` over `wgpu/` (without its `Cargo.lock` and `.cargo-ok`),
commit, then re-apply that commit's diff.
