// The `outdoor` layout shape's group 3 (src/pipelines.rs `Layouts`; H-07): what the water and the clouds read besides
// the scene's groups 0 to 2.

// The water's flow map (pc/water.ts `WaterFlowMap`: a texel a sample of the land and a still one round it; RG its
// way times its speed, 128 still; B its foam), read clamped and linear.
@group(3) @binding(0) var flow: texture_2d<f32>;
// The water's ripples (`water.rs` `ripple_texels`: RG their slope along x and z, 128 level; B their height; A the
// foam's noise, evened out), tiling, with mips.
@group(3) @binding(1) var ripples: texture_2d<f32>;
// The clouds' band's picture (`textures/sky/clouds.png`), linear, tiling round.
@group(3) @binding(2) var clouds: texture_2d<f32>;
@group(3) @binding(3) var clamp_smp: sampler;
// Repeating, trilinear.
@group(3) @binding(4) var repeat_smp: sampler;
