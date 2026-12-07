# Spec: build-effect particles (`crates/client/scene/src/build_fx.rs`)

The sparkles and dust of buy/build mode: a small CPU particle system. Only the particle simulation is to be written
anew; the rings, the pop spring, `Bursts` (the start-position queue), `BuildEffectsCore`, `ParticleSettings`,
`SPARKLES`, `DUST`, `ParticleLayout`/`PARTICLE` and the layout constants are ours and stay.

## What to write

| Item | Kind | Keep |
|---|---|---|
| `ParticleSim` | struct + `impl` (`new`, `emit`, `alive`, `step`, private `create`) | the pub API below; private fields are yours |
| `random_range` | private fn | write whatever helper you need |
| `size_at` | private fn (size over life) | — |
| `animation_ratio` | `pub fn animation_ratio(ms: f64) -> f64` | signature |

Public API used by `crates/client/render/src/interact/fx.rs` (keep exactly):

```rust
pub struct ParticleSim {
    pub data: Vec<f32>,          // capacity × PARTICLE.stride floats, the first `count` particles as drawn
    pub count: usize,            // particles alive
    pub bursts: Bursts,          // where new particles start
    pub settings: ParticleSettings,
    /* private: anything */
}
impl ParticleSim {
    pub fn new(settings: ParticleSettings) -> Self;
    pub fn emit(&mut self, fx: &BuildEffect, count: usize, y0: f64, y1: f64); // bursts.add(...) + count queued
    pub fn alive(&self) -> bool;          // any alive or queued
    pub fn step(&mut self, ratio: f64, rng: &mut dyn FnMut() -> f64);
}
pub fn animation_ratio(ms: f64) -> f64; // 1.0 for a 60 fps frame: ms · 60 / 1000
```

`fx.rs` calls `animation_ratio(dt_ms)` then `step` on sparkles and dust each frame with its own xorshift `rng`
(uniform in [0, 1)), and draws `count` billboards reading `data` through `PARTICLE` (x,y,z at 0..3, colour RGBA at
6..10, size at 16, angle at 17, stride 20). Other slots of the 20 are free for your own use (e.g. velocity, colour
step, age, life, spin). Allocation-free after `new`.

## Behaviour

Units: metres, seconds, colours linear 0..1 RGBA. One `step` is one frame of `seconds = settings.update_speed ×
ratio` (= the frame's ms / 1000 with the game's update speed 1/60).

`step` does, in this order:

1. **Living particles advance** by `seconds`: age += seconds; position += velocity × dt; then velocity += gravity × dt
   (position first: semi-implicit Euler with the old velocity); colour += colour_step × seconds, alpha floored at 0;
   angle += spin × seconds; if the settings have `size_gradients`, size = gradient at age / life. A particle whose
   age would pass its life is advanced only up to its life for position/velocity (dt cut to `life − age_before`; the
   colour/angle still take the full `seconds`, which only matters at its last frame), and then it **dies** in the
   same step. Removal keeps `data` packed: the last particle moves into the freed slot and is advanced in this step
   too (each particle advances exactly once per step).
2. **Queued particles are made** (all of them, in this step): if `count` reaches `capacity`, the rest of the queue is
   dropped. A particle made in a step is not advanced in that step (it shows at its start).
3. `data[..count·stride]` = the state rounded to f32 (keep the simulation in f64).

A new particle, every value uniform in the settings' range (`min..max`, a degenerate range gives its value):
- life in `min_life_time..max_life_time`; emit power in `min_emit_power..max_emit_power`;
- position: `bursts.start(...)` (ours: the first queued burst box with particles left; uniform in it);
- velocity = (uniform per axis between `direction1` and `direction2`) × power;
- size: without gradients uniform in `min_size..max_size`, constant for life; with gradients the first gradient value;
- spin uniform in `min_angular_speed..max_angular_speed`, angle 0;
- colour: a uniform t in 0..1 picks `color1 + (color2 − color1)·t`; then it goes linearly to `color_dead` over the
  life (colour_step = (dead − start) / life; alpha floored at 0).

Size gradient (`[[ratio, size], ...]` ascending): before the first ratio its size; between two points linear; after
the last its size. `[[0, 0.5], [1, 1.6]]` at 0, 0.25, 0.5, 1 → 0.5, 0.775, 1.05, 1.6.

Random draw ORDER and count: free. The game's rng is arbitrary (`fx.rs`: "any uniform numbers do"); only the
distributions above matter.

## Test vectors (current code; constant rng, so independent of draw order)

Effect `BuildEffect { kind: Place, x: 3, z: 5, w: 2, d: 1, y: Some(2.8) }`, `emit(&fx, 2, 0.15, 0.7)` once, then
80 steps of `animation_ratio(16.7)` except step 3 of 50 ms. Shown: particle 0's x, y, z, r, g, b, a, size, angle at
step f (after it), and `count`. Tolerance 1e-5 (f32 output).

```
SPARKLES rng=0.5:
 f0 n=2 [4.000000, 3.225000, 5.500000, 1.000000, 0.930000, 0.650000, 1.000000, 0.190000, 0]
 f1 n=2 [4.000000, 3.264746, 5.500000, 1.000000, 0.931508, 0.657542, 0.978452, 0.190000, 0]
 f3 n=2 [4.000000, 3.417256, 5.500000, 1.000000, 0.937533, 0.687665, 0.892387, 0.190000, 0]
 f10 n=2 [4.000000, 3.645538, 5.500000, 1.000000, 0.948092, 0.740458, 0.741548, 0.190000, 0]
 f30 n=2 [4.000000, 4.056812, 5.500000, 1.000000, 0.978259, 0.891297, 0.310581, 0.190000, 0]
 f45 n=0
SPARKLES rng=0:
 f0 n=2 [3.000000, 2.950000, 5.000000, 1.000000, 0.880000, 0.450000, 1.000000, 0.100000, 0]
 f1 n=2 [2.994990, 2.971710, 4.994990, 1.000000, 0.884008, 0.468370, 0.966600, 0.100000, -0.033400]
 f3 n=2 [2.974980, 3.052184, 4.974980, 1.000000, 0.900016, 0.541740, 0.833200, 0.100000, -0.166800]
 f10 n=2 [2.939910, 3.154214, 4.939910, 1.000000, 0.928072, 0.670330, 0.599400, 0.100000, -0.400600]
 f30 n=0
SPARKLES rng=0.25:
 f0 n=2 [3.500000, 3.087500, 5.250000, 1.000000, 0.905000, 0.550000, 1.000000, 0.145000, 0]
 f1 n=2 [3.496994, 3.117560, 5.246994, 1.000000, 0.907489, 0.561788, 0.973804, 0.145000, -0.016700]
 f3 n=2 [3.484988, 3.231384, 5.234988, 1.000000, 0.917428, 0.608871, 0.869176, 0.145000, -0.083400]
 f10 n=2 [3.463946, 3.391864, 5.213946, 1.000000, 0.934849, 0.691388, 0.685804, 0.145000, -0.200300]
 f30 n=2 [3.403826, 3.609418, 5.153826, 1.000000, 0.984621, 0.927153, 0.161882, 0.145000, -0.534300]
 f45 n=0
DUST rng=0.5:
 f0 n=2 [4.000000, 3.225000, 5.500000, 0.840000, 0.820000, 0.790000, 0.500000, 0.500000, 0]
 f1 n=2 [4.000000, 3.234185, 5.500000, 0.840216, 0.820646, 0.791293, 0.489226, 0.523703, 0]
 f3 n=2 [4.000000, 3.271260, 5.500000, 0.841076, 0.823228, 0.796457, 0.446194, 0.618374, 0]
 f10 n=2 [4.000000, 3.338676, 5.500000, 0.842584, 0.827754, 0.805507, 0.370774, 0.784297, 0]
 f30 n=2 [4.000000, 3.546354, 5.500000, 0.846894, 0.840683, 0.831365, 0.155290, 1.258361, 0]
 f45 n=0
DUST rng=0:
 f0 n=2 [3.000000, 2.950000, 5.000000, 0.880000, 0.840000, 0.760000, 0.550000, 0.500000, 0]
 f1 n=2 [2.994990, 2.953006, 4.994990, 0.879089, 0.840304, 0.762733, 0.533300, 0.533400, -0.016700]
 f3 n=2 [2.974980, 2.965402, 4.974980, 0.875451, 0.841516, 0.773647, 0.466600, 0.666800, -0.083400]
 f10 n=2 [2.939910, 2.989565, 4.939910, 0.869075, 0.843642, 0.792776, 0.349700, 0.900600, -0.200300]
 f30 n=2 [2.839710, 3.073663, 4.839710, 0.850856, 0.849715, 0.847431, 0.015700, 1.568600, -0.534300]
 f45 n=0
DUST rng=0.25:
 f0 n=2 [3.500000, 3.087500, 5.250000, 0.860000, 0.830000, 0.775000, 0.525000, 0.500000, 0]
 f1 n=2 [3.496451, 3.093178, 5.246451, 0.859748, 0.830504, 0.776891, 0.511766, 0.527728, -0.008350]
 f3 n=2 [3.482277, 3.116246, 5.232277, 0.858741, 0.832518, 0.784442, 0.458909, 0.638475, -0.041700]
 f10 n=2 [3.457436, 3.159113, 5.207436, 0.856977, 0.836047, 0.797675, 0.366272, 0.832574, -0.100150]
 f30 n=2 [3.386461, 3.296651, 5.136461, 0.851935, 0.846130, 0.835487, 0.101592, 1.387140, -0.267150]
 f45 n=0
```

Capacity: `ParticleSim::new(SPARKLES)`, `emit(&fx, 300, 0, 1)`, `step(1.0, || 0.5)` → `count` 256, `alive()` true;
another step → still 256 (the 44 over capacity were dropped, nothing died yet).

## Tests, goldens, re-take

- `particles_match_babylon_frame_for_frame` (build_fx.rs tests) compares bit-for-bit with frames recorded from the
  original engine (`crates/client/scene/tests/golden/babylon/buildFx.json`); it depends on the original's random draw
  order, which is not specified. Remove it (and the fixture, unless another test reads it); replace it with the
  vectors above (1e-5) plus: particles start inside their burst box, every particle dies at exactly its life,
  alpha reaches the dead colour's alpha at death, `count ≤ capacity`.
- `rings_spread_and_fade_the_pop_springs` and `tests/golden/buildFx.snap` cover the rings and the pop (ours): must
  stay identical.
- Run: `M1_RUN=local cargo nextest run -p client-scene build_fx`; then the render crate compiles against it
  (`cargo check -p client-render --target wasm32-unknown-unknown`).
- Look: in buy mode place, upgrade and sell a piece of furniture and build/remove a wall: sparkles rise and fall
  back fading in ~0.5–1 s, dust drifts out/up, grows and fades. No screenshot golden covers particles.
