# Inventory: light, shadow, post and reflections

Paths are relative to `web/src/render/`. `pc/` is the PlayCanvas renderer being replaced. Line numbers are from origin/main v0.9.0 (281959669).
Costs are from comments and git log. Unless a line says otherwise they are M3 Pro, 1080p, WebGPU, Medium, `?bench=village` (`quality.ts:10-12`).
Presets (L/M/H) are in `quality.ts:250-252`.

## 0. A game frame's passes, in order (WebGPU, game camera)

| # | Pass | Target / format | When drawn |
|---|------|-----------------|------------|
| 0 | Whole frame skipped (held frame) | the canvas keeps its last texture | Menus' town standing still, or the game paused with nothing changing (`pc/heldFrames.ts:1-23`). Afterwards it draws SETTLE frames, then `settleMs` more, so late shadow or mirror redraws land. |
| 1 | Sun shadow, still casters | `sunStillCasters` depth texture at the map's size and format, origin bottom (`pc/sunShadows.ts:661-669`) | Only when something still changed (`stillChange`, `:607-632`) or `moved()` was called |
| 1b | Copy still into the sun map | `copyTextureToTexture` of depth, outside a pass (`pc/sunShadows.ts:549-551`) | Every sun redraw, while the split is active |
| 1c | Sun shadow, movers (no clear) | sun map: depth32F, PCF3 (`SHADOW_PCF3_32F`, `:411`), 1024/2048/4096 texels a side | `shadowUpdateMode=THISFRAME`: urgent changes at once, poses at `shadowRate` 15/30/30 Hz. Never when nothing changed. In the menus' town it is realtime every frame (`:464`). |
| 2 | Lamp shadow atlas | 2048² depth32F atlas in 4 squares of 1024 (`pc/lampShadows.ts:117-127`); one spot map per lamp | Once when a lamp takes a slot, then on caster change or a resident in its room, at `lampShadowRate` 15/15/30 (`:308-318`). Preset L0/M2/H4 lamps. |
| 3 | Mirror reflections, 0..N cameras | `mirrorN` RGBA16F + depth, MSAA as the preset. The size is a power of two, a share of the screen (`pc/mirrors.ts:309-336, 375-382`). Viewport and scissor are the glass's on-screen rectangle (`:701-736`). | Only while on screen and dirty, rate-limited (§9). These cameras have priority game−2 (`:329`), so they draw before the game camera. The sun pass runs at most once a frame for the game camera and all reflections together (`:286-306`). |
| 4 | Save thumbnail camera | Only on save (`pc/thumbnail.ts:65`, priority game−1); reuses the chain via `PostProcessing.attach` (`pc/post.ts:397-424`) | Rare |
| 5 | Contact-shading depth prepass (M/H) | Scene depth, full size (PlayCanvas `RenderPassPrepass`) | Each frame while contact > 0. Skipped entirely when the town view fades contact to 0 (`pc/post.ts:126-135, 520-530`). Materials marked `withoutContact` (lawn, plants) are left out, about half the prepass triangles (`:146-178`). |
| 6 | SSAO + 2 blurs (M/H) | Half-size colour, LINEAR-filtered (patched, `:136-143`) | Each frame. The blurs are off when contact = 0, but the SSAO itself still draws plain white (`:482-493`). |
| 7 | Scene (forward, clustered lights) | M/H: RGBA16F, MSAA 4×. L: RG11B10F (fallback RGBA16F), 1× (`pc/post.ts:208-210, 363-368`). | Every drawn frame |
| 8 | Bloom: half copy + down/up chain | PlayCanvas `CameraFrame` bloom, `blurLevel` 16 | Night only. By day `bloomPass` and `scenePassHalf` are disabled (`:482-490`). Cost 0.15-0.4 ms (H, commit 59c7f5d08). |
| 9 | Compose: image processing (+ night grade on M/H) | The canvas. On L it goes to `gameFxaaSource` instead: RGBA8 when lean, else RGBA16F (`:261-274`). | Every drawn frame |
| 10 | FXAA 3.11 + night grade (L only) | The canvas (`pc/post.ts:213-248`) | Every drawn frame on L |

Not passes (folded into lit fragments): cloud shadows (§6), land haze/veil (§7), night grade (§12, inside pass 9/10), room lights (§4), daylight uniform (§5).
CPU per frame: lamp fades and selection, the mirror pick, sun redraw scheduling. All are allocation-free.

---

## 1. Time-of-day lighting — `shared/environment.ts`
- **Player sees:** sun arc, golden hour, moonlit night, exposure that adapts ("camera" compensation at night).
- **How:**
  - Pure maths. `lightingAt(minute, LOOK, out)` (`:56-96`) lerps the look's keyframes (`render/look.ts`): sun/sky/env intensity, exposure, lamps level, sun/sky/ground/clear/zenith colours.
  - `night = smoothstep((lamps-0.3)/0.7)` (`:70-71`).
  - The sun arcs east→west between SUNRISE 6 and SUNSET 20 (`:18-19, 80-87`). At night a fixed "moon" direction (0.35,-1,0.25).
  - The intensity fades to 0 over ±0.4 h at the handover, so shadows never jump (`:21, 90-95`).
- **Optimizations:**
  - No allocations after the first call (`:55`).
  - `sunTurned` (`:98-108`): the sun's direction (and so the whole sun map) changes only after a 0.25° turn. Without it every 0.5-min step turned it 0.07-0.11° (commit 21fbe839e). Colours still step every half minute.
- **Update policy:** `PlayCanvasRenderer.applyLighting` runs when the clock moves ≥0.5 game-min (`LIGHT_STEP`), at most every 100 ms (`pc/PlayCanvasRenderer.ts:198-200, 3133-3140`). At speed ≥3 the step is the preset's `lightingStep` (L 10 min, M/H 0.5). Reason: at speed 5, 20 updates/s cost CPU p95 4.7-6 ms (`quality.ts:96-100`).
- **Consumers:** see `applyLighting` (`pc/PlayCanvasRenderer.ts:3478-3530`):
  - sun colour = linear colour × intensity × `SUN_UNITS`
  - sky hemispheric fill
  - env intensity × `ENV_UNITS`
  - fog colour and clear colour (linear)
  - post exposure × `LOOK.exposure`
  - night grade, bloom glow, lamps, window emissive, street night
- **Rebuild:** trivial. Port to Rust and share it with the sim.

## 2. Light units — `pc/lightUnits.ts`
- Calibration constants that convert the look's units (Babylon PBR, ≤0.3.2) to the shading:
  - `SUN_UNITS=1/π` (`:26`)
  - `SKY_UNITS=1` (`:34`)
  - `ENV_UNITS=1.05`: PlayCanvas takes (1−F0) off the ambient a second time (`:44`)
  - `SPECULAR_UNITS='2.8'`: direct-specular scale, the best compromise between noon and golden hour (`:56`)
  - `LAMP_GLASS=1.5`: lit glass × colour, so it clears the bloom threshold (`:66`)
- Calibrated against pictures from `?diag=linear,nosims` and `?lightmix=sun,sky,env` at 8 hours (`:12-18`).
- **Rebuild risk:**
  - These numbers compensate for PlayCanvas BRDF quirks (the double (1−F0), GGX keeping 1/π).
  - Our own BRDF should drop the quirks and keep the look. That means re-calibrating against reference shots, or reproducing PlayCanvas's lit pipeline exactly.
  - Keep a `?lightmix` / `?diag=linear` equivalent for that calibration.

## 3. Interior lamps — `pc/lamps.ts`
- **Player sees:**
  - Lamps the household bought, each a warm pool of light.
  - A dim ceiling fill in rooms without a lamp.
  - Lamps fade when switched (0.25 s).
  - A room's fill fades out as everyone in it falls asleep (1.2 s), and its window glow goes with it.
  - Basements and windowless rooms are lit by day too.
  - Shade and fire glow, window glow, garden pools of light.
  - (`:1-36`)
- **Light set:**
  - Fixed pool of lights, made once: 32 clustered (`clusteredLamps`, M/H) or 4 (L) (`:55-56, 185-186`).
  - Lamps are sorted first, then the storey in view, switched-off lamps last (`assign`, `:287-308`).
  - Point light, or a spot light when the shade has a direction (`RoomLight.dir`), or when the lamp casts shadows. A lamp without a shade that casts is a spot with a 180° inner cone ("all round", `:316-328`). Its cluster bounding box is overridden to a sphere (`:224-233`).
  - Intensity 0 by day, and a zero-intensity light is left out of the clusters, so no shader compile (`:9-12, 506`).
- **Units and falloff:**
  - `LAMP_POWER 7.5`, `FILL_POWER 0.35` with fill intensity `4+min(area,30)·0.35` and range `4+√area·1.4` (`:61-74, 489-496`).
  - `LAMP_UNITS=1/π`.
  - Physical 1/d² with PlayCanvas's range window. The range is set to `REACH=2×` the reach, capped at 7 m, so the window doesn't cut the tuned falloff (`:16-23, 75-76, 507`).
  - A shade's cone is a spherical Gaussian with a 90° half-angle (`SHADE_CONE`). L's 4 lights use the glTF cone (`shaders/roomLights.ts:28-38`).
  - Colour: `LOOK.lampColor`. The sRGB/linear intensity hack `setIntensity` (`:617-625`) is a PlayCanvas artefact; drop it.
- **Night exposure trick:** in basements and windowless rooms a light is `NIGHT_EXPOSURE/exposure`, as bright to the eye as at night (`:88-89, 484-488`).
- **Room flux:**
  - Sums each room's lamp flux and feeds `roomLight()` (§4).
  - Bounce colour = `ROOM.bounce·LAMP_POWER·LAMP_UNITS`·lampColor (`:200-201`).
- **Room mask:**
  - `markRooms` (`:358-402`) builds a u16 texel per tile per shown storey.
  - A tile split by a diagonal wall gets a room per half (`ROOM_SPLIT`, `ROOM_SPLIT_DN`).
  - Ids above the limit become 0, "lit by every lamp".
  - The shaders skip any lamp whose room ≠ the fragment's room. The fragment is classed at a point 0.1 m out along its normal (`shaders/roomLights.ts:10-27`).
  - Meshes excluded from lights (landscape, street) skip the cluster loop entirely (`:24-26`; `exclude`, `:265-267`).
  - `?roomlights=0` turns it off (`:237`).
- **Measured:**
  - Clustered lamps at night: 4.3 ms on WebGPU, 1.6 ms on WebGL2.
  - By day ≈0, because dark lamps are left out of the clusters (before that, 3.1/0.8 ms) (`quality.ts:55-59`).
- **Update policy:**
  - `frame()` does fades only, with no allocations (`:432-441`).
  - Lights and glows are re-applied only when a fade changed something, and only at night, in the basement, or with dimmed rooms (`:437-440`).
  - `onChanged` marks the mirrors stale (`:170, 470, 511`), but only when something drawn changed (commit 37cf13d01).
- **Warm-up:** `warm()` draws a lamp shadow map over the lot once behind the loading veil, so the shadow pipelines exist before dusk (`:334-341`; `pc/lampShadows.ts:243-257`).
- **WebGL2-only (drop):** `?lights=forward`, forward lights, all-point lights (`:11-12, 182-184`).
- **Rebuild:**
  - Our own clustered (or tiled) light culling, in compute.
  - Per-light: room id, a cone as a spherical Gaussian or glTF, a range window, a shadow slot.
  - The per-fragment room test against the room-mask texture.
  - A per-mesh "no lamps" flag.
  - Fine on wgpu (a storage-buffer light list plus a compute cluster pass). PlayCanvas does its clustering on the CPU and uploads textures.

## 4. Room light (bounce, sky share) — `shared/roomLight.ts`
- **Why:** lamps have no bounce. Without this, the unlit sides of things in a lamplit room took the night's blue, and the grade then made the room lavender (`:6-9`).
- **Night:**
  - `roomLight(flux, area, lamps)` (`:48-52`) gives, per room, `bounce` (0..1): ambient lamplight from every side.
  - It also gives `sky`, the share of the sky fill, ambient and moon left in the room. `ROOM.sky 0.15` when the room is fully lamplit.
  - Both ease in over `night` [0.4, 0.85] of the lamps level (`:33`).
- **Day:** `roomDay` (`:39-42`) applies `dayAmbient`/`dayFill` 1.14 and a warm `dayTint #FFEEDA`. It goes back to the garden's values at night.
- **Data:** `RoomLightState.light` is a texel per room (`ROOM_LIGHT_ROOMS 256`, `shaders/roomLights.ts:58`), written by `lamps.applyRoomLight` (`pc/lamps.ts:515-524`). Day values go through `lib.setRoomDay` (`:422`).
- **Rebuild:** a per-room uniform/storage array plus the room-mask read. Cheap.

## 5. Daylight uniform — `pc/daylight.ts`
- `game_daylight` 0..1 is one value per device (`:17-20`). It fades the lawn stripes, the shade round things on grass, and the leaves' warm top light at night (`:1-10`).
- It defaults to day for preview devices (`:23-25`).
- **Rebuild:** one field in the frame uniform buffer.

## 6. Cloud shadows — `pc/cloudShadows.ts`, `pc/shaders/clouds.ts`
- **Player sees:** soft patches of shade drifting over the land by day. Only the sun is dimmed, so a cloud's shade is cooler than the sun beside it (`:1-11`).
- **How:**
  - A 256² R8 tiling map (`SIZE`, `:35`) of fbm noise (3 octaves, 12 cells over 380 m, smoothstep cover 0.55-0.68), built on the CPU once per device (`:38-49`).
  - Every lit fragment reads it at world xz: `lightColor *= 1 − w·tex(xz·z + xy)`, directional light only (`shaders/clouds.ts:24-28`).
  - No pass and no draw.
- **Uniform** `game_cloud`: offset xy, 1/span, strength (`:77-79`):
  - The offset drifts with `WIND.dir` at 1.3 m/s (`:107-115`).
  - Strength 0.35 × day; at night the moon casts none (`:118-121`).
  - Frozen under Reduce motion or frozen time, and resets for fixed-step playback (`:101-105`).
- **Preset:** L off. It is compiled out (`withoutCloudShadows`, `:55-57`) because L/WebGL2 measured 2.58 → 2.65 ms. M/WebGPU is within noise (`quality.ts:202-207`). When off, a 1×1 blank texture is bound (`:65-71`).
- **Rebuild:** trivial. One sampled texture plus a vec4 in the frame UBO. The noise could be generated in a compute shader.

## 7. Land haze: veil + curtain — `pc/landHaze.ts`, `pc/shaders/fog.ts`, `shared/skyMap.ts`
- **Player sees:** from far out (New game's land shots, the town view looking past a small land's corner), the land's edge fades into the haze, which matches the sky dome behind it. There is no hard cut edge and no green skirt wall (`pc/landHaze.ts:1-23`).
- **Veil:**
  - A per-fragment fade by world xz inside the game's fog function (`setLandVeil`): clear inside, whole by the landscape's own edge.
  - Clear at the eye, whole from `VEIL_NEAR`.
  - Strength from smoothstep(650, 1050 m) of the camera distance, or how far the eye is over the fade band (`:31-33, 97-101`).
  - What the veil takes goes to the dome's colour behind the fragment (`gameSkyAt`), not to the flat haze colour (`shaders/fog.ts:22-30`).
- **Curtain:**
  - One mesh, about 2,700 tris round a medium land (`:15-18`). It closes the cut edge from above the ground down to below the sea sheet.
  - The material is unlit, with the fog chunk replaced by `skyFog`, so it takes the dome colour (`:51-63`).
  - It is rebuilt only when the box, land or layer key changes (`:73-89`).
  - In the game it shows only while the cut edge is in view (`hold`, `shared/landVeil.ts cutInView`).
- **Fog (shaders/fog.ts):**
  - Exp² fog using eye distance, not depth, so it is as thick at the sides as in the middle.
  - The factor is pow 2.2 into linear.
  - `game_fogFrom` offset: the town view starts the haze at a share of the camera distance (`shaders/fog.ts:5-21`).
- **Sky map (shared/skyMap.ts):**
  - The dome colour is evaluated analytically at the 4 dome vertices round a direction and bilerped exactly as the dome triangles interpolate (32 segments; rows 35, cols 69; `:12-15, 36-42, 73-81`).
  - Done with uniforms, not a texture, because WebGL2 ground programs already use 16 textures (`:5`). **WebGL2 constraint: drop it.** A small sky LUT texture is fine on WebGPU, but the per-vertex match must be kept, or the dome must also come from the same LUT.
- **Optimization:** the uniforms are re-told only when they change, compared in f32 with a 0.002 hysteresis (`pc/landHaze.ts:117-123`). No allocations.
- **Rebuild:** straightforward as frame uniforms plus fog code in the uber-shader.

## 8. Sun shadows — `pc/sunShadows.ts`
- **Player sees:** soft sun and moon shadows round the viewed lot. They fade softly in a circle at the edge, and beyond it everything is lit.
- **Map placement:**
  - A fixed square round the viewed lot, radius ≈30 m (`setSquare`, `:431-443`). It is not fitted to the camera, so texels keep their size and place while the camera turns (`:6-11`).
  - PlayCanvas's directional `cull` is handed 8 points of a sphere round the square, with `relief` added for hilly land (`:222-252`).
  - The rest is PlayCanvas's: the light camera turns with the sun, snaps to whole texels, and fits its depth to the casters.
  - Single cascade (`:412`).
  - In the menus' town it is camera-fitted, drawn every frame, with no edge fade (`setOverview`, `:458-467`).
- **Filter and bias:**
  - PCF 3×3 on depth32F (`:411`).
  - Normal offset 0.75 texel (`NORMAL_OFFSET_TEXELS`, `:58-65, 422-425`).
  - Slope-scaled depth bias `0.02` (×−1000 polygon offset; `:66-73`).
  - 4096 and 5×5 were trialled and not kept: 1.2-3.4 % of pixels changed, no visible gain (commit eb70ea2cf).
- **Edge:**
  - An engine patch of `lightFunctionShadowPS` (`:254-320`).
  - Outside the map the fragment is lit.
  - The last 15 % of radius² fades to lit (`SHADOW_EDGE_FADE`, `:55`; after Babylon's `frustumEdgeFalloff`, `:1-4, 274-290`).
- **Casters:**
  - The world layers, plus a `shadowOnlyLayer` that no camera draws (`pc/layers.ts`). It holds the house lid over its rooms (sun only through windows and doors), the woods drawn whole, and L's merged object shadows (`:36-39`).
  - Casters outside the square are culled.
  - Preset flags `landscapeShadows`, `streetShadows`, `characterShadows`: L has none of the three (`quality.ts:121-139`). Residents off saves 38 draws.
- **Redraw policy (the big optimization):**
  - `SHADOWUPDATE_NONE` by default. A redraw happens only on `moved()` (`:474-477`).
  - Urgent changes draw at once: the sun turned, the walls, a thing placed.
  - Non-urgent changes (cars, doors, moving parts, chairs) and `posed()` for residents are throttled to `shadowRate` 15/30/30 Hz (`:488-512`).
  - Cars and residents call `reaches(x,z)`, the square + 8 m (`CASTER_REACH`, `:78, 451-455`). Movement outside it never redraws.
  - Paused: nothing redraws.
  - `onMoved(urgent, casters)` tells the mirrors and lamp shadows (`:353`).
  - Measured: 1.2 ms by day / 1.5 ms by night at 2048 before culling and on-change redraws. Now about 1/3 of the frame's draws in play, and none while still (`quality.ts:20-25`).
  - A breathing resident would redraw every frame: 181 casters, 0.9 ms CPU + 0.6 ms GPU. `shadowRate 0` costs about 22 fps (`quality.ts:27-35`).
- **Still/mover split (`stillPasses`, `drawStill`, `drawPass`, `:119-137, 525-591`):**
  - A second depth texture holds everything that doesn't move on its own.
  - A pose redraw does `copyTextureToTexture(still → map)`, then draws only the movers (residents and moving parts, `movers` callback) without clearing.
  - About 40 of 220 draws in the village (commit 8438c4749), and pixel-identical to a full draw.
  - Memory: 16 MB at 2048, 64 MB at 4096 (`quality.ts:33-34`).
  - `?diag=wholeshadows` disables it (`:18, 329-333`).
- **Still-picture invalidation (`stillChange`, `:607-632`)**, checked in order:
  - map changed
  - light view×proj differs by more than `VIEW_NOISE` 1e-6 per element (row 3 means 'depth', else 'view')
  - the caster list changed (any order is fine: depth is order-independent)
  - per caster: a `castKey` hash for keyed instanced draws (parked bikes and cars: only the copies that can cast into the map count, `:599-601`), else instance count + AABB
  - A why/by counter feeds the bench (`draws`, `:367`; commit 5264cc5aa).
- **Fit stabilization (`fitSquare`, `:162-198`):**
  - PlayCanvas refits on every redraw, with ±2.4e-7 float noise as the camera turns, and fits depth to every caster box. A car anywhere along the sun's line used to redraw the still picture.
  - Now the previous fit is kept when position is within 1 mm, size within 1e-5, and the casters lie inside the old depth ±5 cm (`:200-216`).
  - Result: the still picture redraws about once per sun step near the centre (commits 85c09e63c, 762ed68fc, 1acdcf855: a bike ridden off cost about 130 draws, now 0).
- **Lost device:** the still picture is invalidated (`:402, 738-740`).
- **WebGL2-only (drop):**
  - the `activeFramebuffer` reset after the blit (`:552-557`)
  - the GLSL edge chunk
  - the origin-bottom concern (`:649-652`) becomes moot when we own the map layout
- **Hard on raw wgpu:**
  - Reimplement the ortho light fit: texel snapping, depth range fitted to the casters in the square, sphere bound, relief.
  - Keep the fit stable without PlayCanvas noise. Our own deterministic fit can snap and keep the depth range with hysteresis directly.
  - GPU-driven change detection: the per-draw AABB/count/castKey checks become per-instance "dirty in shadow square" flags, or version counters written by the sim or upload, and a compute cull into a shadow indirect buffer split still/movers.
  - Copy depth to depth: `copy_texture_to_texture` on Depth32Float is allowed in WebGPU (whole subresource).
  - The movers pass loads depth (`LoadOp::Load`).

## 9. Mirrors (planar reflections) — `pc/mirrors.ts`
- **Player sees:** real reflections in the nearest mirrors. Others stay glossy glass.
- **Count:** L1/M1/H2 (`quality.ts:250-252`), within 40 m (`RANGE`, `:78`), facing the camera, on screen, nearest first. Slots are kept stable to avoid flicker (`:503-515`).
- **Glass:** a flat stand-in quad or disc (40 segments) per glass face, drawn as a thin instanced draw (`:416-436, 1069-1092`).
- **Reflection camera:**
  - View = mirror matrix × game view; `flipFaces` (`:654-682`).
  - Projection = game projection with a Lengyel oblique near plane on the glass plane, no clip-plane shader variants (`:683-700`).
  - The projection is then narrowed to the glass's screen rectangle + 2 texel pad, and viewport/scissor are set to that rect (`:701-749`).
  - The camera sits at the reflected eye (lighting, sorting and clusters read it).
  - It draws the world layer, linear, no tonemap, into RGBA16F, MSAA as the preset (`:314-336`).
- **Size:** each side × `mirrorScale` (0.4/0.5/0.75), eased up when small, nearest power of two, capped at the screen's floor power of two (`:375-382`). At 1080p that is 1024×512 (L/M) and 1024² (H). Memory +7/+25/+50 MB (`quality.ts:80-85`).
- **Culling inside a reflection:**
  - Helpers and glasses are hidden by name regex (`HELPER`, `:111`). A glass drawn into its own target would be a feedback loop, which WebGPU rejects (`:556-561`).
  - Residents are drawn only if their head-top box (0.4 half-width, 1.9 m down) passes the 5-plane frustum: 4 planes from the reflected eye through the glass edges, plus the glass plane (`view5`, `:851-902`; `seesResidents`, `:905-927`).
  - A `game_simShown` row bitmask (16 bits per float, up to 64 residents) is set per reflection layer so the resident shader skips the other rows (`:19-21, 967-975`).
  - Never-culled draws (resident parts, contact shadows, quilts, props) are kept only if they are relevant (`:943-959`).
  - Measured: 67 draws per reflection, down from 437 (`quality.ts:74-78`).
- **Sun shadows shared:** reflection cameras reuse the game camera's light render data, and the sun pass happens once a frame (`:281-306`).
- **Glass shader:**
  - Unlit. Emissive = pow(pow(refl, 1/2.2)·0.92 + tint, 2.2) (`:113-136`).
  - Sampled through `game_mirrorLookup` = the game view×proj at draw time, mapped to UV (`:756-767`). A held reflection stays on the glass as the camera moves; only parallax lags.
- **Redraw policy:**
  - Held between draws: the camera is off and the target keeps its picture.
  - Dirty when:
    - the camera's view×proj changed by more than 1e-5
    - the glass moved
    - a shown resident posed
    - `changed()` was called: sun, lamps, things placed or moving, doors, fans, fire/screen flicker (commit d66238e99)
  - Rate: `mirrorRate` 10/10/0 Hz. 0 means every frame something changed.
  - Plus the size-based `mirrorPeriod` (`:92-100`): a glass covering ≤2 % of the screen redraws at most 12 Hz, one covering ≥15 % every change, linear between (commit 67df669fa).
  - `due = max(due+every, now+0.75·every)`: steady while it keeps changing, never two draws in a row after a still spell (`:545-549`). `EARLY` 4 ms of slack (`:103`).
  - The whole pick is skipped on frames where nothing can be due (`due()`, `:780-797`).
  - A target is released 10 s after its last use (`KEEP_MS`, `:80, 392-404`).
  - Measured: M with the camera swinging past a mirror, −6 % fps, +1.0 ms CPU, +0.1 ms GPU. High's two mirrors, always redrawn as before 2026-11-27, cost −20 % (`quality.ts:86-95`).
- **Warm-up:** draws every slot unculled with all residents, to make the pipelines behind the veil. A pipeline first made in play costs tens of ms (`:556-628`).
- **Per frame:** no allocations.
- **WebGL2-only (drop):** the lookup's V flip is +0.5 on GL and −0.5 on WebGPU (`:759`). On WebGPU only, fix it to the top-left origin.
- **Hard on raw wgpu:**
  - The oblique near plane must be re-derived for WebGPU's [0,1] clip z (Lengyel's formula as written is GL [−1,1]: `qw=(1+P10)/P14`, `P10=cz·s+1`). With reversed-Z, re-derive again.
  - Per-view culling: the reflection is a separate view in the GPU cull (5 planes, a per-view resident mask, helper exclusion flags).
  - Needs a light-cluster build per reflection view, or reuse of the main view's clusters (PlayCanvas re-clusters from the reflected eye).
  - MSAA resolve per mirror target.

## 10. Lamp shadows — `pc/lampShadows.ts`, `shared/lampShadows.ts`
- **Player sees:** a lamplit room's furniture and residents shadow the lamp light on floor, walls and each other. L none, M 2 lamps, H 4 (`quality.ts:61-72`).
- **Choice:**
  - Lamps that can cast (`RoomLight.casts`), are lit, and are on the storey in view; the `count` nearest the camera target.
  - Hysteresis: a lamp already casting has its distance counted ×0.7 (`keep`) (`shared/lampShadows.ts:12-28`; `choose`, `pc/lampShadows.ts:260-274`).
  - None from the town view (`whole()`).
  - Shadows fade in and out over 0.4 s via `shadowIntensity` (`:41-56, 213-240`). Strength 0.8, so some light remains (else the night grade turns it navy, `:50`).
- **Map:**
  - Each casting lamp becomes a spot light with one map (point lights would need 6).
  - A 156° cone (`fov`), with a 5° fade at the cone edge in the shader (`gameLampShadow`; `game_lampShadowCone` cosines, `:117-127`).
  - About 2.3 cm per texel under a ceiling lamp; PCF 3×3.
  - 2048² atlas split into 4 fixed 1024² squares (`atlasSplit=[2]`), so a lamp keeps its square. PlayCanvas would sort by screen size and redraw on a move (`:19-20`).
  - Bias 0.1, normal bias 0.03 (`:47-49`).
- **Casters:** the lot's things and residents only. Not the house: a lamp lights only its own room, so walls would only shadow themselves. Not lamps that can cast (self-shadowing) (`:21-24`).
  - PlayCanvas `ShadowRendererLocal.cull` is wrapped to swap in the cone and the caster list (`:96-114`).
- **Redraw policy:**
  - When a lamp takes a slot. When casters move (`moved(urgent)`).
  - When a resident moves in that lamp's room (`residents(rooms)`), at `lampShadowRate` 15/15/30 Hz (`:194-210, 307-318`).
  - Otherwise the map is kept.
  - Lamps re-placed keep their casting slot by key (`placed`, `:166-192`).
- **Measured** (village by night, M/WebGPU, maps redrawn at the rate): none 4.00 ms / 515 draws; 2 lamps 4.26 ms / 526; 4 lamps 4.72 ms / 530 (`quality.ts:66-69`).
- **Rebuild:** spot-light shadow atlas, per-lamp caster list (lot things + residents), cone override, PCF. Fine on wgpu. The caster list becomes a cull flag (lot things + residents, no house).

## 11. Merged object shadows (Low) — `pc/objectShadows.ts`
- **What:** on L (`mergedObjectShadows`) every opaque body mesh copy on the lot is baked into world-space position-only meshes for the sun map. The furniture costs a few shadow draws instead of about 100 (`:1-13`; `quality.ts:140-145`).
- **Details:**
  - Chunks of ≤32,768 vertices, 16-bit indices (`CHUNK_VERTICES`, `:31`).
  - A moved copy re-bakes only its own chunk. Before, a full upload was 3 MB per frame on a big lot, with 100 ms hitches (`:10-12`).
  - Uploads are batched in a microtask (`bake`/`flush`, `:142-162`).
  - Mesh reads are cached per mesh (`:60`).
  - Shadow-only layer, cull none.
  - On L, moving parts don't cast. See-through things cast from their own draws.
- **Rebuild:** with GPU-driven instanced indirect draws, the sun pass is already a few multi-draw-indirect calls, so baking is likely unnecessary. Its intent ("few shadow draws on weak GPUs") is met by MDI. Low is WebGPU-only now, and integrated-Intel bandwidth is the concern. If a position-only shadow vertex stream helps, keep a positions-only vertex buffer per mesh.

## 12. Post chain — `pc/post.ts`, `pc/shaders/post.ts`, `shared/imageProcessing.ts`, `pc/nightGrade.ts`
- **Scene target:**
  - Linear HDR in the look's units.
  - M/H: RGBA16F, MSAA 4 (`msaaSamples`). MSAA costs 3.0 ms of M's 10.6 ms by day, about 100 MB/frame of traffic, about 4.5 ms on Intel (`quality.ts:37-43`).
  - L: RG11B10F (`leanTargets`, `:209-210`), 1×, then FXAA.
  - All passes run at full canvas size.
  - The clear colour is linear (`sceneLinear`, `:35-39`).
- **Image processing** (Babylon port, shaders/post.ts:7-30), every step always runs, driven by uniforms:
  - exposure
  - vignette: multiplied before tonemap; its shape follows the aspect; weight from the look; stretch 0.5; colour (0.02,0.02,0.04) (`:197-203`; `shared/imageProcessing.ts:154-169`)
  - ACESFitted (Hill), clamp
  - gamma `pow(1/2.2)`, not the sRGB curve
  - contrast
  - analytic colour curves: highlights, shadows, global saturation, CPU-side uniform maths (`shared/imageProcessing.ts:115-134`, checked against fixtures)
  - Uniforms only, so the look changes live with no compile (`:31-33, 532-541`).
- **Night grade** (`nightGrade.ts:26-48`):
  - In display space, clamped 0..1. Desaturates and blue-tints (`NIGHT_TINT` 0.8, 0.94, 1.45) the dark, non-warm tones.
  - Keeps warm pixels (r−b) and very bright ones.
  - Amount = `l.night·LOOK.nightGrade`, ×0.3 in the basement (`pc/PlayCanvasRenderer.ts:274, 2666`). Off below 0.001.
  - It is not a pass: it sits at the end of the compose, or of the FXAA on L. Order: IP → FXAA → grade (`:10-14`).
- **FXAA:** FXAA 3.11 quality 12, verbatim (`shaders/post.ts:22-24`). Uses a `MALI` define on Mali GPUs (`:228`) and an `GAME_SRGB_TARGET` define (`:227`).
- **Bloom:**
  - PlayCanvas bloom. Threshold = `BLOOM.white` 1.6 / exposure (it follows exposure), soft knee at half the threshold. Intensity 0.3 × glow, `blurLevel` 16 (`:66-78, 459-472`).
  - Glow = `l.night`, or 1 in the basement (`pc/PlayCanvasRenderer.ts:2667`).
  - Lamp glass is about 3.0 at night, streetlamps 2.7, lit windows 2.8. Sunlit walls at dusk reach 0.75-0.80, so they don't bloom (`:68-76`).
  - By day: strength 1e-6 and passes disabled (`BLOOM_IDLE`, `idlePasses`, `:80-81, 482-493`), so the targets aren't recreated at dusk.
  - `frame.update()` is called only when the threshold or intensity changed (`:470-472`).
  - Cost 0.15-0.4 ms on H.
- **Contact shading (SSAO, M/H):**
  - PlayCanvas `SSAOTYPE_LIGHTING`: AO applied inside lighting, not multiplied on the picture.
  - radius 0.5 m, intensity 1.5, power 1, 16 samples, minAngle 25, scale 0.5, blur on (`CONTACT`, `:83-94, 369-374`).
  - Applied to the sky fill and ambient in full, and to the sun and lamps × `CONTACT_DIRECT` 0.35 (`shaders/softLook.ts:56-62`).
  - Requires a depth prepass, which is why L has none (`quality.ts:194-201`).
  - The SSAO target is patched to LINEAR filtering, because nearest showed blocks on a plain wall (`:116-117`).
  - `withoutContact` (`:146-178`) keeps the lawn and plants out of both the SSAO shader and the prepass, about half the prepass triangles.
  - `setContact(1 − townBlend(radius))` fades it out in the town view (`pc/PlayCanvasRenderer.ts:1410, 1652`). At 0 the prepass is skipped (about 1/3 of a town's draws) and the blurs are off (commit 58112dfcc, ec35d23a2).
- **Diag:**
  - `?diag=albedo|normals|linear` drop IP and grade.
  - `noaa`, `nonight`, `noao`, `nobloom` (`:26-29, 181-194`).
  - `?msaa=`.
  - Dev pages use `pageLook`: ACES in-material via a chunk replacement (`:584-593`).
- **Thumbnail:** `attach()` reuses the chain at the target's size. Uniforms are shared; the vignette keeps the canvas aspect (`:391-424`).
- **Warm-up:** `warm()` enables every idle pass for one frame so their shaders compile behind the veil (`:495-513`).
- **WebGL2-only (drop):** `webglMsaaSamples` and MSAA 2× (`quality.ts:44-48`), and the GLSL variants.
- **Rebuild:**
  - MSAA4 + resolve.
  - A prepass that can share depth with the scene's pass. Better: write the scene's depth once, with an optional depth-only prepass that is also used for early-Z.
  - SSAO with its own blur. PlayCanvas's SSAO algorithm (sample kernel, minAngle) must be reproduced to keep the look, and `SSAOTYPE_LIGHTING` means AO is a texture read in lighting. Without a prepass, AO would come one frame late.
  - Bloom: PlayCanvas's down/up chain, a soft-knee threshold, 16 blur levels. Must match visually.
  - Compose + FXAA: trivial, the WGSL already exists.
  - Fuse compose + grade + (L) FXAA where possible. FXAA needs neighbours, so it stays a separate pass.

## 13. Sky IBL — `pc/env.ts`
- **Input:** `.pcenv`, gzip: 6 RGBE cube faces already in engine space, plus 9×RGB SH, built by `cargo envconv` (`crates/tools/src/envconv.rs`) (`:1-12, 56-88`).
- Validated by magic `IDLLENV1` and a header (`:58-65`).
- **GPU:** PlayCanvas `EnvLighting.generateLightingSource` → `generateAtlas` does GGX prefiltering on the GPU once per device, shared by all scenes (`:82-87`).
- **Early fetch:** `index.html` prefetches the file (`earlyEnvironment`, vite.config) (`:90-101`).
- **SH:** feeds ambient (`material.ambientSH`) with the irradiance the look was calibrated on.
- **Intensity:** `envIntensity·ENV_UNITS` per lighting step.
- **Rebuild:**
  - Need our own GGX prefilter (compute, once) to a cube with mips, or an equivalent of the atlas.
  - Must match PlayCanvas's roughness→mip mapping and its env BRDF (`shaders/envBrdf.ts`), or re-tune.
  - Better: do the prefilter offline in `cargo envconv` and ship it prefiltered. That also saves startup GPU work.

## 14. Contact shadow blobs — `shared/contactShadow.ts`
- **Player sees:** each model's footprint darkness on the floor (plinths and feet darkest, raised tops lighter). Residents' contact shadows are separate.
- **How:**
  - CPU, once per model at rest.
  - Rasterize every triangle top-down on a 128² grid (32² tiles × 4 supersample), keeping the lowest height per cell (`:53-108`).
  - shade = 1/(1+(h/HALF)²). Two passes of separable box blur (`BLUR` 0.12 m). alpha = 255·PEAK·√shade. Margin 0.3 m, peak 0.8, half 0.5 (`:34, 109-125`).
  - Tiles are 32² R8 with a clear border ring (`:13-15, 124`).
  - Packed into a square-ish atlas (`contactAtlas`, `:154-167`). One instanced draw reads it, a tile per copy (`pc/lotContents.ts`).
- **Rebuild:** data only. Keep the CPU bake (or move it to the Rust art crate) and draw it as instanced decal quads from the instance buffer.

## 15. GPU timing and counters — `pc/gpuTiming.ts`
- **GpuTiming:**
  - Per-pass timestamp queries on WebGPU, named by target (`canvas`, `shadow`, `mirror0`, `scene`…).
  - Frame time = first pass's start → last pass's end, because passes overlap (`:6-11, 46-139`).
  - A 60-frame rolling average (`:41-42`).
  - A frame over 1000 ms means a missing stamp: Metal drops the end stamp of an empty shadow pass, so the passes' sum is used instead (`:116-121`).
- **DrawCounts:** draws and triangles split into all / sun shadow / reflections (`:141-199`). Triangles are counted per draw (index/3 × instances), so full-screen triangles count too.
- **ShaderWatch:** shader modules and render pipelines made, optionally logged with the phase and material (`?diag=shaders`) (`:210-300`).
- **colorBytes/depthBytes:** target memory accounting (`:302-313`).
- **WebGL2-only (drop):** the `EXT_disjoint_timer_query` whole-frame path (`:10-11`).
- **Rebuild:**
  - wgpu `Features::TIMESTAMP_QUERY` (in-pass `timestamp_writes`), a query-set resolve, and async readback a few frames late.
  - Our own counters are trivial. Indirect draws hide the counts, so count on the GPU (atomic in the cull) or read back the indirect args.
  - Pipeline-creation counting is ours.
  - Keep the same metric names so bench history stays comparable (`:1-5`).

## 16. Lens / camera constants — `shared/lens.ts`
- fov 0.7 rad (a slightly long lens: the dollhouse look). near = max(0.3, distance/50), far 1600 (`:15`). The near rule exists to stop z-fighting of roads 1.2 cm above the ground from the town view (`:13-14`).
- Orbit limits: radius 6-95, beta 0.3-1.35 (`:10-11`). Default pose (`:17`).
- Town view blends from 120 to 400 m, max 900 (`townBlend`, `:24-31`). It drives contact fade, fog-from, and lamp-shadow off.
- **Rebuild:**
  - Use reversed-Z with a float depth buffer. That removes the near-plane hack and improves the far town.
  - The mirror oblique projection, shadow fits and SSAO depth reconstruction then need to agree with it.

---

## Cross-cutting notes for the designer
- **Every "redraw only on change" path** must keep its rule:
  - the sun map (+ still/mover split + fit hysteresis + castKey)
  - lamp maps at a rate
  - mirrors held, at a rate and by size
  - held frames
  - bloom and SSAO passes off when idle
  - the prepass off in the town view
  - lighting steps throttled, sun turns of at least 0.25°
  
  These are the main measured wins. A GPU-driven design needs per-instance dirty/version data to decide shadow and mirror invalidation without CPU walks over draws.
- **Warm-ups:** PlayCanvas compiles lazily, so lamp shadows, mirrors and bloom are each warmed for one frame. With our own fixed pipeline set, create every pipeline up front (or async with `create_render_pipeline_async`) and delete the warm-ups.
- **Engine patches to replace with first-class code:**
  - shadow-edge fade (`sunShadows.ts:254-320`)
  - lamp cone and casters cull wrap (`lampShadows.ts:96-114`)
  - sun cull and fit (`sunShadows.ts:222-252`)
  - mirror sun-pass sharing (`mirrors.ts:286-306`)
  - SSAO filter and prepass hooks (`post.ts:119-178`)
  - bloom and SSAO pass disabling (`post.ts:482-493`)
  
  All of them exist only to bend PlayCanvas, and become plain design in our renderer.
- **Uniforms held per device** (`game_daylight`, `game_cloud`, `game_cloudMap`, `game_sunShadowFade`, `game_lampShadowCone`, fog and veil, sky dome, exposure, curves, vignette, night): put them in one frame uniform buffer.
- **Coordinate mirroring:** PlayCanvas space is the game's space mirrored in z (`space.ts`). It is visible in `cloudShadows.ts:94-97`, `mirrors.ts:640-648`, `lamps.ts:301-302` and `skyMap.ts:45-47`. Our renderer should use game space directly. `.pcenv` faces are pre-mirrored (`env.ts:3-5`), so `envconv` must change too.
