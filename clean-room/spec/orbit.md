# orbit: clean-room spec (X-03) — implement LAST, the owner judges the feel in play

File: `crates/client/scene/src/orbit.rs`. `OrbitControls` is the play camera's and the town view's orbit: a pose
(`alpha`, `beta`, `radius`, `target`) moved by pointer drags, the wheel and held keys, with inertia that is the
same at any frame rate. The input-to-motion part was ported from an engine's arc-rotate camera; the distance
shaping (`OrbitShape`, `pan_bounds` with held tilt/target, `pan_radius`, the middle button) is the game's own.

## Public interface (all kept as is; only bodies are rewritten)

```rust
pub enum Interaction { Rotate, Pan, Zoom }
pub fn pointer_interaction(button: i32, ctrl: bool) -> Option<Interaction>   // ours, kept
pub struct OrbitLimits { pub radius: [f64; 2], pub beta: [f64; 2] }          // kept
pub struct PanBounds { x0, z0, x1, z1 }   pub struct Target { x, y, z }      // kept
pub trait OrbitShape { beta, inset, wheel, key_zoom }                         // ours, kept
pub struct OrbitControls { pub alpha, beta, radius, target, limits,
    angular_sensibility_x, angular_sensibility_y, panning_sensibility, wheel_delta_percentage, wheel_precision,
    map_panning, pan_radius, pan_bounds, shape, key_angular_speed, key_panning_sensibility,
    key_zooming_sensibility, buttons, enabled, inertial_panning_x, inertial_panning_y, + private state }
impl OrbitControls {
    pub fn new(alpha, beta, radius, limits) -> OrbitControls
    pub fn inertia(&self) -> f64;            pub fn set_inertia(&mut self, v: f64)            // turn + zoom
    pub fn panning_inertia(&self) -> f64;    pub fn set_panning_inertia(&mut self, v: f64)
    pub fn inertial_alpha_offset(&self) -> f64;   pub fn set_inertial_alpha_offset(&mut self, v: f64)
    pub fn inertial_beta_offset(&self) -> f64;    pub fn set_inertial_beta_offset(&mut self, v: f64)
    pub fn inertial_radius_offset(&self) -> f64;  pub fn set_inertial_radius_offset(&mut self, v: f64)
    pub fn take_moved(&mut self) -> bool                                       // ours, kept
    pub fn stop_inertia(&mut self)                                             // kept (calls the setters)
    pub fn pointer_down(&mut self, pointer_id, button, ctrl, x, y) -> bool     // kept
    pub fn pointer_move(&mut self, pointer_id, x, y)
    pub fn pointer_up(&mut self, pointer_id) -> bool                           // kept
    pub fn blur(&mut self)                                                     // kept
    pub fn wheel_event(&mut self, delta_y: f64, line_mode: bool)
    pub fn key_event(&mut self, key_code, ctrl, alt, meta, down: bool)
    pub fn step(&mut self, dt_ms: f64, key_scale: f64)
    pub fn check_limits(&mut self)                                             // ours, kept
}
```

In the stubbed tree `Xy`, `Movement` (its fields and `Movement::new`, plain initialisation) are left as
scaffolding; every method with motion logic is a `todo!`. The private state (the `Movement` struct, the inertial fields, the held keys, the `view_alpha/beta` pair) is free:
restructure it as you like, as long as the public behaviour below holds. The fields `check_limits` (kept) reads and
writes must still exist or be adapted there: `own_beta`, `held_beta`, `own_target`, `held_target`, `beta_at`,
`target`, `inertial_panning_x/y`, and it calls `set_inertial_radius_offset(0.0)`.

Callers: `crates/client/scene/src/camera/play.rs` (`PlayCamera`: new, set_sensitivity, set_left_drag, step via
`self.orbit.step(dt_ms, max(0.05, dt_ms·60/1000))`, stop_inertia, set_inertial_beta_offset(0), check_limits),
`crates/client/scene/src/town_camera.rs` (town view + its tests), `crates/client/app/src/main_loop/lot_view.rs`
(wires pointer/wheel/key events: `pointer_down/move/up`, `wheel_event(dy, delta_mode == 1)`, `key_event`),
`crates/client/scene/src/camera_rig.rs` (stop_inertia).

## Conventions

- Game space is left-handed, y up (see `math.md`). `beta` is the polar angle from +y (0 = looking straight down,
  π/2 = level); `alpha` the azimuth. The eye sits at `target + radius · (cos α · sin β, cos β, sin α · sin β)`
  (this is how `overview_camera.rs` and the camera code place it). The camera's forward is the opposite of that
  unit vector.
- The camera's right axis = normalize(up × forward) with up = +y (a left-handed look-at), i.e. for forward f:
  right = normalize(f.z, 0, −f.x). The camera's up axis = forward × right.
- Pointer coordinates and deltas are CSS pixels; `x` right, `y` down. Wheel `delta_y` as the DOM gives it (positive
  = scroll down = zoom OUT), pixels, or lines with `line_mode` (one line = 40 px: the usual browser line height).
- Key codes are DOM `KeyboardEvent.keyCode`: up 38, down 40, left 37, right 39, zoom in 187 ('=+') and 107
  (numpad +), zoom out 189 ('-') and 109 (numpad −), and 220 (backslash: recognised as a camera key but does
  nothing; it is a held key that contributes no input).
- Times are milliseconds; the reference frame is 1/60 s ("per frame" below means per 1/60 s).

## Behaviour

### Drag (`pointer_move`)
Only for the drag's own pointer (`pointer_down` stored it), and only while `enabled` (the stored last position
updates either way). Per move with deltas (dx, dy) px since the last move:
- Rotate: the turn input grows by `(−dx / angular_sensibility_x, −dy / angular_sensibility_y)` radians (alpha, beta):
  dragging right turns alpha down, dragging down lowers beta (looks more from above).
- Pan: if `panning_sensibility != 0`, the pan input grows by `(−dx, +dy) / panning_sensibility` metres in the camera's
  (right, up) axes, and `moved` is set (rotation does not set `moved`).
- Zoom / None: nothing.
Input collected between two `step`s is applied in the next `step` (input "accumulates", step "consumes").

### Wheel (`wheel_event`, only while `enabled`)
Let w = −delta_y px (×40 in line mode); w > 0 zooms in.
- `wheel_delta_percentage` p ≠ 0 (the game's mode, p = 0.012 × sensitivity): the zoom input is a share of the
  radius: `z = w · 0.01 · p · R · shapeWheel(R)` (shapeWheel = `shape.wheel(R)`, 1 without a shape), then divided by
  `(1 + p)` when zooming in, multiplied by `(1 + p)` when zooming out (so an in-and-out pair does not drift outwards).
  For zooming in, R is not the current radius but an estimate of the radius once the zoom already under way (the
  current inertial radius offset plus this z) has run out: walk the geometric series of that inertia (subtract it,
  multiply by `inertia()`, at most 20 terms, stop early when the remaining term is < 0.001 in size or reaches the
  remaining radius), clamp at ≥ 0, and recompute z there. Effect: fast repeated wheel-ins slow down as the camera
  closes in rather than overshooting.
- p = 0: `z = w / (wheel_precision · 40)` metres.
- A non-zero, non-NaN z is added to the zoom input (positive = radius shrinks) and sets `moved`.

### Keys (`key_event`, then each `step` while `enabled`)
- Ignored entirely when `meta` is held. Every key-down (camera key or not) records the current ctrl/alt state; only
  camera keys (list above) go into the held set (no duplicates); key-up removes them. `blur` clears the held set and the drag.
- Each `step`, for every held key (backslash skipped), its action: zoom keys → Zoom; else ctrl → Pan; else alt →
  Zoom; else Rotate.
  - Rotate: direction left = alpha −1, right = alpha +1, up = beta −1, down = beta +1; speed =
    `key_angular_speed · key_scale` radians. The summed direction is normalised (diagonals are not faster) and
    times the speed goes into the turn input.
  - Pan: left = x −1, right = +1, up = y +1, down = y −1; speed `key_scale / key_panning_sensibility` metres;
    normalised the same way; sets `moved`.
  - Zoom: up or zoom-in key adds `(key_scale / key_zooming_sensibility) · shape.key_zoom(R)` to the zoom input,
    down or zoom-out subtracts it (not normalised; each key adds); sets `moved`.

### Inertia (`step`): the core of the feel
Each `step(dt_ms, key_scale)`: keys (if enabled) → this frame's motion from the collected input → apply turn and
zoom → apply pan → apply the legacy offsets → `check_limits()`.

The input becomes motion through a velocity with exponential decay that is frame-rate independent:
- Per axis (turn x/y, pan x/y, zoom) with inertia k (turn and zoom: `inertia()`, pan: `panning_inertia()`) and
  frame time dt (ms; 0 means "unknown": use the last known frame time, else 1/60 s):
  - The velocity decays by the factor `k^(dt / (1000/60))` per frame (k per reference frame).
  - An input of P units (px-derived radians, metres) collected since the last frame is fed in so that
    (a) at exactly 60 fps the first frame moves exactly P, and the following frames P·k, P·k², … ;
    (b) at any frame rate the TOTAL motion from that input is P / (1 − k) (k < 1), and its time course follows the
    same exponential curve as at 60 fps, sampled at the actual frame times;
    (c) with k ≥ 1 (degenerate), the input is fed as P per frame-time worth of velocity, without the normalisation.
  - A velocity under 1e-6 per ms in size with no input this frame snaps to 0.
  - When every velocity and every collected input is 0 and there was no input, the frame produces no motion.
- Turn motion (Δα, Δβ) and zoom motion Δz apply as: alpha += Δα (or −Δα when beta < 0: the orbit's "upside-down"
  side), beta += Δβ, radius −= Δz.
- Pan motion (Δx, Δy) moves the target by `Δx · right + Δy · up` of the camera as it was DRAWN LAST FRAME (alpha and
  beta as they were at the start of this `step`, before this step's turn). First both are scaled by
  `max(1, radius / pan_radius)` if `pan_radius` is set and non-zero (ours: the same drag crosses the same share of
  the screen at any zoom). With `map_panning` the vertical component of the move is dropped (the target slides on
  its horizontal plane); without it the move is in the camera's right/up plane. A degenerate right axis (looking
  straight down the y axis) uses length 1 instead of normalising.
- Legacy offsets: `inertial_alpha/beta/radius` (set by `set_inertial_*_offset`) are applied each step as
  turn/zoom deltas, then multiplied by `inertia()`; each snaps to 0 once below 0.001 in size. `inertial_panning_x/y`
  (plain public fields) likewise as a pan, decayed by `panning_inertia()`. These are per FRAME, not per time (the
  game only zeroes them; keep that).
- Getters `inertial_*_offset()` report what is left of that axis's motion: the legacy offset if non-zero, else the
  input collected and not yet consumed, else this frame's motion delta with sizes under 0.001 reported as 0.
  Setters store the legacy offset; setting 0 ALSO cancels that axis's velocity and collected input (alpha and beta
  share the turn velocity, so zeroing either stops both). `stop_inertia` (kept) zeroes all three and the panning.
- `check_limits` (ours, kept): radius clamp first (clamping cancels zoom inertia), then beta (with the shape's
  limits for the radius), then the target to the pan bounds (stopping legacy panning at the edge).

## The feel (what the owner will judge; must match)
The game's settings (`play.rs`, `town_camera.rs`): inertia 0.82 per 1/60 s for turn, zoom and pan;
angular sensibility 1000 px per radian (÷ the player's sensitivity, min 0.25); panning sensibility 90 px per metre
(÷ sensitivity) at radius ≤ 24 m, growing with the radius past that; wheel 1.2 % of the radius per 100 px
notch-equivalent (× sensitivity), ±(1 + p) asymmetry; keys 0.01 rad per 60-fps frame, key pan 1/50 m, key zoom
1/25 m per frame, `key_scale = max(0.05, dt·60/1000)`. Library defaults in `new` (used by tests): inertia 0.9, pan
inertia 0.9, sensibilities 1000/1000/1000, wheel precision 3, wheel percentage 0, keys 0.01/50/25, buttons [0,1,2].
Consequences that define the feel: a drag of D px turns by D/1000 rad immediately in the first frame and by
D/1000/(1−0.82) ≈ 5.56·D/1000 rad in total; the glide decays to 1/e in about 5 frames (~84 ms) and is below
0.001 rad within ~0.5 s. Those totals and time constants must match; sub-frame ordering is free.

## Test vectors (current code)

All with `step(dt, 1.0)` unless said. "default" = `OrbitControls::new(0, 1, 30, limits radius [2, 400], beta
[0.1, 1.5])` as `new` leaves it (inertia 0.9). "game" = the same plus `wheel_delta_percentage 0.012`,
`panning_sensibility 90`, `map_panning`, `pan_radius Some(24)`, `set_inertia(0.82)`, `set_panning_inertia(0.82)`
(as play.rs / town_camera.rs). F = 1000/60 ms. Drags: `pointer_down(1, button, ctrl, 0, 0)`,
`pointer_move(1, dx, dy)`, `pointer_up(1)`, then the steps. Values printed to 9 decimals.

Turning, frame-rate independence:

| case | after | alpha | beta |
|---|---|---|---|
| default, left drag (100, 50), dt F | 1 frame | -0.100000000 | 0.950000000 |
| | 2 frames | -0.190000000 | 0.905000000 |
| | 3 frames | -0.271000000 | 0.864500000 |
| | 100 ms (6 frames) | -0.468559000 | 0.765720500 |
| | 500 ms | -0.957608842 | 0.521195579 |
| | 400 frames | -0.999840732 | 0.500166495 |
| same, dt 2F (30 fps) | 1 frame (33 ms) | -0.190000000 | 0.905000000 |
| | 2 frames | -0.343900000 | 0.828050000 |
| | 100 ms | -0.468559000 | 0.765720500 |
| | 500 ms | -0.957608842 | 0.521195579 |
| | 400 frames | -0.999856659 | 0.500166495 |
| same, dt F/2 (120 fps) | 1 frame (8.33 ms) | -0.051316702 | 0.974341649 |
| | 2 frames | -0.100000000 | 0.950000000 |
| | 3 frames | -0.146185032 | 0.926907484 |
| | 100 ms / 500 ms | -0.468559000 / -0.957608842 | 0.765720500 / 0.521195579 |
| game, left drag (100, 50), dt F | 1 / 2 / 200 frames | -0.1 / -0.182 / -0.555465908 | 0.95 / 0.909 / 0.722303518 |
| game, same, dt 2F | 1 / 2 / 200 frames | -0.182 / -0.3043768 / -0.555465908 | 0.909 / 0.8478116 / 0.722321363 |
| game, drag 20 px per frame for 3 frames (move then step), release | frames 1, 2, 3 | -0.02, -0.0564, -0.106248 | 1 |
| | settled | -0.333252285 | 1 |
| default, beta = -0.5 (limits beta [-1.5, 1.5]), drag (100, 0) | settled | +0.999840732 (sign flipped) | -0.5 |
| game, drag (0, -2000) | settled | 0 | 1.5 (clamped at the limit) |
| game, drag (100, 0), every step dt = 0 (unknown) | 1 frame / settled | -0.1 / -0.555465908 | 1 |

(The tail differences 0.999840732 vs 0.999856659 and 0.500166495 vs 0.500157951 come from where the 1e-6 velocity
snap cuts in at different frame times: below the tolerance that matters, any rewrite may differ there by < 1e-3.)

Panning (game: map panning, pan_radius 24; alpha 0, beta 1 unless said):

| case | target after 1 frame | target settled |
|---|---|---|
| right drag (90, 0), r 30 | (0, 0, -1.25) | (0, 0, -6.944340879) |
| right drag (90, 0), r 12 | (0, 0, -1.0) | (0, 0, -5.555472704) |
| ctrl+left drag (0, 90), alpha 0.7, r 30 | | (-2.869721073, 0, -2.417132715) |
| ctrl+left drag (0, 90), alpha 0.7, r 12 | | (-2.295776858, 0, -1.933706172) |
| default (no map panning, pan sens 1000), right drag (50, 100), alpha 0.7 | | (-0.091178596, 0.841336965, -0.730310617) |
| game, `inertial_panning_x = 0.5` set, no input | | (0, 0, 3.466159736) |

Wheel (radius; starts at 30):

| case | after 1 frame | settled |
|---|---|---|
| game, `wheel_event(100, false)` (out) | 30.364320000 | 32.023918583 |
| game, `wheel_event(-100, false)` (in) | 29.667260261 | 28.151536578 |
| game, `wheel_event(3, true)` (out, lines) | 30.437184000 | 32.428719885 |
| game, `wheel_event(-3, true)` (in, lines) | 29.606230270 | 27.812478389 |
| game, in 100 px, stepped at 30 fps | | 28.151536578 |
| default (precision 3), out 100 px | | 38.333171973 |
| default, in 100 px | | 21.666828027 |
| game, r 3 (min 2), `wheel_event(-1000, false)` | | 2.301112708 (the estimate stops it short of the limit) |

Keys (game; key down, 10 steps, key up, then settle):

| keys | at release | settled |
|---|---|---|
| left (37) | alpha -0.337255366 | alpha -0.555477643 |
| up (38) | beta 0.662744634 | beta 0.444522357 |
| ctrl + left | target z -0.843138415 | target z -1.388781492 |
| ctrl + up | target x -0.455549630 | target x -0.750361843 |
| alt + up | radius 28.650978536 | radius 27.777855468 |
| plus (187) | radius 28.650978536 | radius 27.777855468 |
| minus (189) | radius 31.349021464 | radius 32.222144532 |
| left + up together | | alpha -0.392755166, beta 0.607244834 (normalised diagonal) |
| left, 5 steps of dt 2F with key_scale 2 | | alpha -0.555485349 (as at 60 fps) |
| left with meta held | | nothing moves |

Legacy offsets and getters:
- default, `set_inertial_alpha_offset(0.1)`, `set_inertial_radius_offset(1.0)`, one step F: alpha 0.1, radius 29;
  then `inertial_alpha_offset()` = 0.09, `inertial_radius_offset()` = 0.9; settled: alpha 0.990302263, radius
  20.009550050.
- After a radius clamp at the limit, `inertial_radius_offset()` = 0.
- game, left drag (100, 0) not yet stepped: `inertial_alpha_offset()` = -0.1 (the collected input); after one step:
  -0.1 (this frame's delta); 30 steps after release: 0. `take_moved()` after a pure turn: false.

Tolerance: 1e-9 relative on the settled totals and on each listed frame (they are plain f64 sums); the rewrite has
no reason to differ more. If it does by design (e.g. a different but frame-rate-independent first-frame split), the
settled totals must still agree to 1e-6 and the owner judges the feel.

## Tests that check it

- `cargo nextest run -p client-scene -E 'test(/orbit|town_camera|camera::play|camera_rig/)'`:
  `orbit::tests` (button map, pan bounds), `town_camera::tests` (wheel out to the town's max without a jump,
  the tilt eases into the bird's-eye range and back, shape set mid-use, target held over land, the same input moves
  the play camera the same with or without the town view), `camera::play` tests.
- `cargo nextest run -p client-app` (lot_view's input wiring) and the client's camera pins if any re-take.
- No golden or fixture of Babylon output exists for the orbit. Nothing is expected to change; the owner plays it.
