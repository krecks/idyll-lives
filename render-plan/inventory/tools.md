# Inventory: interaction, previews, debug and bench

Scope: `web/src/render/pc/{picking,placing,placementGhost,handles,selectionMarker,buildFx,buildPreviews,thumbnail,landCursor,landDebug}.ts`, `web/src/render/preview/*`, `web/src/debug/*` (renderer-facing parts), what `tools/bench/*.mjs` need from the page, and the tests under `web/tests` that touch `render/pc`. Paths are relative to `web/src/` unless they start with `tools/` or `web/tests/`. `PCR` = `render/pc/PlayCanvasRenderer.ts`.

Notes that apply everywhere:
- **Coordinates.** Game space is z-mirrored against PlayCanvas (`pc/space.ts`, root scale (1,1,-1)). Upper storeys are drawn in "render rows": a storey's lot rows are shifted back by `rowOf(k)` and lifted by `k*WALL_HEIGHT` (2.8 m). The storey layer entity (`PCR:4579 setStorey`) does that lift. Every interaction module converts between lot rows and render rows. The new renderer must keep this, or move it into one transform.
- **Redraw policy.** Every interaction setter calls `pictureChanged()` (`PCR:1382`), which tells held frames (`pc/heldFrames.ts`) to draw again. `placing.animating` (ghost in hand or an effect playing) keeps frames drawing (`PCR:1372`). A paused game with nothing changing draws 0 frames: 545 draws and 3.3 ms GPU (WebGPU, Medium) dropped to 0, main thread 3.4-4.7 ms dropped to 0.4-0.5 ms (commit 8bcccaf48). The new renderer needs the same "changed" contract.
- **Sync API.** `pick`, `pickPlane`, `pickOnWall`, `objectBox`, `project`, `simHead`, `handleAt`, `buildingAt`, `pickLand`, `heightAt`, `cameraPose` are synchronous and called from main-thread pointer handlers (`render/types.ts:542-608,804`). With the renderer in a worker, they need a main-thread mirror in SharedArrayBuffer (camera matrices, pick boxes, the heightfield, head positions) or an async API change in `game/`. **This is the biggest cross-cutting design decision in this area.**
- **Drop.** All GLSL halves of `ShaderMaterial`s (`vertexGLSL`/`fragmentGLSL`), every `isWebGPU` / bottom-up readback branch, and every `backend: 'webgl'`/`?renderer=webgl` path are WebGL2-only.

---

## 1. Picking (`pc/picking.ts`, `PCR:4105-4148`, `PCR:3917`)

- **Player:** clicking or hovering the floor, furniture, plates on tables, walls (wall items), neighbours' buildings, and the land.
- **How:** analytic and on the CPU. There is no GPU picking (`picking.ts:1-14`).
  - `pick(x,y)` (`:47`): it builds a ray from the camera (`GameCamera.ray`, `camera.ts:119`, which uses the last frame's projection and the current pose). The ray hits the plane of the floor in view (`storey*WALL_HEIGHT`) and gives `ground` back in lot rows (`+rowOf(storey)`). It then slab-tests every `LotContents.placed` box (`rayBox`, `:119`) and skips wall items that went with a lowered wall (`wallItemHidden`). After that it tests `lot.items.placed` (food and dishes), and an item wins when it lies within `ITEM_REACH`=0.3 m along the ray of the nearest object (`:34,75`).
  - `pickPlane(h)`: the last ray against the level `h` above the floor in view.
  - `pickOnWall(axis,line,storeyRow)`: the ray against a wall plane in render rows. It gives back `along` and `y` above that storey's floor (`:95`).
  - `objectBox(id)`: the drawn height and bottom.
  - `buildingAt` (`PCR:4109`): the ray against each lot's house footprint prism (`rayPrism`, `shared/buildingPick.ts`). The prism runs from the ground min-0.5 up to ground max + walls height (`lotWallsHeight`) + `PICK_ROOF`. The viewed lot's own ground wins if it is nearer. It is off in town mode.
  - `pickLand` (`PCR:3917`): it marches the ray over `scape.heightAt` and then bisects (`shared/landBake.ts:658 marchToGround`), less the datum.
- **Residents:** they are not ray-picked. The game projects `simHead` (`PCR:4487`, head position less the datum) through `project` (`PCR:2010`, `camera.ts:173`, view×proj from the entity's current transform) and compares on screen.
- **Data:** `LotContents.placed` and `items.placed` (boxes per placed thing: `minX..maxZ`, `y0`, `bottom`, `height`, `host`, `pop`, `shadow`), the camera, the storeys, `world.plots`, the landscape heightfield.
- **Perf:** the ray and the result objects are reused, and nothing is allocated except the result (`:13`). Each pick is a linear scan of one lot's placed list.
- **Rebuild:** do it in the main thread or in Rust over shared memory. GPU readback picking is not needed, and it would add latency. The boxes must match what is drawn (pickers skip hidden wall items and the hidden held object).

## 2. Placing coordinator (`pc/placing.ts`)

- **Player:** buy mode's thing in hand, a picked-up object hidden where it stood, and build effects.
- **How:**
  - `setPlacementGhost` (`:81`): while the ghost is a wall item, `raiseWalls(true)` stands the walls whatever the wall mode.
  - `setHeldObject(id, moved)` (`:101`): it hides the object and its "riders" (`host===id`) and their contact shadows. It does this by rewriting each instance's matrix with its first 12 floats zeroed (scale to nothing; an all-zero matrix would make w=0) through `lot.rewrite(target, m)`, and saves the originals (`:182-199`). On "moved" it waits up to 1500 ms for the next world to show the object in its new place, or it shows the object again if the move was refused (`:108`).
  - `cutWallItems(bits, down)` passes the cutaway bits plus the held id to `LotContents`.
  - `buildEffect(fx)` (`:114`): no effects in town mode. It converts z to render rows and y to the storey, plays the ring and particles, and pops the placed object (unless held).
  - `worldBuilding()` / `objectsBuilt()` drop pops and hidden refs, because the buffers are replaced (`:123-135`).
- **Redraw:** `animating` = ghost shown or fx playing (`:138`). The sun's shadow map is marked moved while pops grow (`:145`) and on hide or show (`:198,205`).
- **Rebuild:** "hide an instance" should become a per-instance visibility bit or flag in the instance storage buffer, not a matrix rewrite. Riders and shadows must follow the same bit.

## 3. Placement ghost (`pc/placementGhost.ts`, `pc/shaders/ghost.ts`)

- **Player:** the thing in hand floats about 7 cm above the floor or above the top it goes on. It bobs (0.035 m at 3.4 rad/s), glides to its tile (exponential, rate 22/s) and turns the short way round (rate 16/s), and springs in on a new pick (`1-e^{-8t}cos14t` for 0.6 s) (`:235-275`).
  - Where it fits: the real model with its own materials and a **green arrow** on the use tile.
  - Where it does not fit: a **red see-through copy**, alpha 0.36 pulsing ±0.14 at 9 rad/s, with a red arrow (`:251,360-369`).
  - The arrow turns by quarter turns only and ignores the free `turn` (`:205-220`).
  - Reduced motion: still, no spring, no pulse (`:246`).
- **How:** it keeps its own copy of the model (`buildModel`, keyed `model|kind|resize|colors`, `:31,319`). A resize keeps the old shape until the new one is built. Without the model's file it shows the stand-in box straight away from then on, until `fileArrived` (`:291`), and glows are dropped (`:336`). It draws one instance per mesh on the **over layer** (`layers.ts:61`: drawn after the world, depth cleared, lit by the world's lights, before the immediate layer). It casts and takes no shadow.
  - The red shader (`shaders/ghost.ts`) is Babylon-derived Blinn-Phong without specular: sun diffuse + hemispheric sky/ground (hemi dir (0.2,1,-0.3) normalised), then times the vertex colour (`GAME_GHOST_COLORS` variant), then `pow 2.2`. No env, no lamps, no fog. Both faces use the front normal, alpha-blended, no depth write.
  - Light comes from `light(l)` at each lighting update (`:281`).
  - Tree leaf cards (`MaterialLibrary.isCutout`) are left out of the red copy, because that shader has no alpha test (`:371-382`).
- **Perf:** a matrix per draw per frame. No allocations (Float64Array `now`, the matrix written out by hand to avoid boxing, `:254`). No shader compiles when the tint changes (alpha and arrow colour are uniforms written in place, `:14-15`). A warm-up draws the red copies once over each vertex layout found in the world (`PCR:3409-3425 drawRedCopies`), so the first red ghost does not stall.
- **WebGL2:** the GLSL halves.
- **Hard:** depth-clear-then-draw inside the scene pass. In wgpu either start a second render pass on the same MSAA colour with the depth cleared, or draw with its own depth attachment. It must still get the clustered lamps and the world lights. One red pipeline per vertex layout: unify layouts so one pipeline covers all.

## 4. Resize handles and hover tile (`pc/handles.ts`)

- **ResizeHandles (player):** blue arrows (`#4FA7E8`, hot `#9AD4FF`) around the object picked in Buy mode, or a door or window in Build mode. There is one per side it can grow towards and one up or down for height. Floor arrows lie flat (xz), wall arrows stand in the wall plane (xy), and the height arrow billboards about y (`:93-101,121-131`). They are drawn over everything: blended, no depth test or write, last bucket (`drawAfter(...,127)`, `pc/meshes.ts:100`), unlit, in linearised sRGB.
  - Their size stays about constant on screen: scale = clamp(dist/9, 0.55, 2.6), length 0.42 m (`:21,96`).
  - Picking is by screen distance ≤ 26 CSS px from each arrow's projected middle (`at`, `:104`; `PCR:4162 handleAt`).
  - Positions come from the game in lot rows and are converted to render rows (`PCR:4150`).
  - Entities are rebuilt only when the list's ids, dirs or wall flags change (`:79`). No allocations per frame.
  - There are 4 tiny meshes: a 7-vertex outline (shaft quad + head triangle).
- **HoverTile:** a 0.92 m square at y 0.025, accent `#5B7CFA`, alpha 0.35, unlit, blended, in lot rows under the storey layer (`:150-189`).
- **Frame:** `handles.frame(eye)` runs every frame after the camera (`PCR:1297`).

## 5. Selection marker (`pc/selectionMarker.ts`, `PCR:3232`)

- **Player:** a soft four-point sparkle star over the selected resident's head, in the mood colour (`LOOK.marker[slot]`, with `EMOTION_MOOD` mapping emotion to slot 0..4, `:23`).
- **How:** three camera-facing draws from one matrix each:
  - The star (`model.marker`) has computed per-vertex shading: a hot core brighter on faces turned to the viewer (`:155-162`), unlit emissive, cull back.
  - An outline as an **inverted hull**: positions pushed 0.009 m along their normals, front faces culled, colour ×0.16/0.13/0.12 (`:165,236`).
  - A glow disc: 64 px radial gradient, `BLEND_ADDITIVEALPHA`, no depth write, nudged 0.04 m behind (`:84-118,226`).
  - Motion: bob ±0.03 at 1.5 rad/s, breathing ±5 % at 2.4 rad/s (none with reduced motion). It grows with distance: `1+min(2.2,max(0,d-5)*0.06)`. It floats 0.07 + 0.19·grow above the head top (`:194-202`).
  - It uses the renderer's "shown" clock, so it freezes while a frame is held (`PCR:3239`). It is hidden in town mode or when the resident is not drawn.
- **Perf:** only 3 matrices and 3 colour uniforms per frame, no allocations (`:9-11`). The `HOT=1.45` workaround exists because PlayCanvas clamps an emissive vertex colour to 1 (`:27-31`); this is PC-only and should be dropped.
- **Related:** the resident's **selection ring** on the ground lives in `shared/characters/residents.ts:664 select / writeRing` (pulsing r=0.95·scale·(1+0.03 sin 2.4t), rotating 0.5 rad/s, hidden while lying). It is the character inventory's, but must not be lost.

## 6. Build effects (`pc/buildFx.ts`, `shared/buildFx.ts`, `pc/shaders/buildFx.ts`)

- **Player:**
  - A ring spreads over the footprint for 0.65 s (`RING_TIME`, a pool of 8, lifted 0.045 m, colour per kind in `RING_COLORS`).
  - Sparkles appear for new or upgraded furniture, dust for walls going up or down, a puff for things sold.
  - A placed object pops into place: its instance matrix is scaled by a spring for 0.6 s (`popSpring`, `POP_TIME`) (`shared/buildFx.ts:27-36,236`).
- **How:**
  - `BuildEffectsCore` decides what plays.
  - `ParticleSim` is a **step-for-step port of Babylon 9.30's CPU particle system** (the same random draw order). `web/tests/buildFx.test.ts` checks it number for number against recorded fixtures (`web/tests/fixtures/record-babylon.ts`).
  - The renderer draws everything in **one instanced quad draw** (capacity 8 + sparkles cap + dust cap, `pc/buildFx.ts:22`). Per instance there are 16 floats: centre+size, rgba (gamma), angle+kind (0 ring flat on the floor, 1 sparkle billboard, 2 dust billboard).
  - The shader goes to linear, samples all 3 textures outside branches (WGSL uniformity) and picks one by kind. It uses one premultiplied blend (sparkle additive, the others over), no depth write, `slopeDepthBias -6` so rings lie over the floor.
  - Textures: Canvas2D ring (256 px), sparkle (64 px), puff (64 px) with mipmaps (`:165-223`).
  - The draw is on the **effects layer**: after the opaque draws, before the world's blended draws (`layers.ts:37`). It is never culled.
  - Pops write the instance matrices of the placed object's draws (`popWritten`, `:105`) and `writeMoving` its moving parts.
- **Perf:** when idle the draw is off and nothing runs. While playing, one upload per frame and no allocations (`:8-10`).
- **WebGL2:** the GLSL halves.
- **Rebuild:** keep `ParticleSim` exact (port it to Rust with the fixture test, or keep it in TS and upload). Ring and particle shapes can be analytic in WGSL (no Canvas2D textures in a worker).

## 7. Build-mode previews and overlays (`pc/buildPreviews.ts`)

Everything here is on the storey layer, in lot rows (`:1-22`). All "films" are unlit `StandardMaterial`s with a per-draw `material_emissive` (linear), a fixed alpha, `BLEND_NORMAL`, no depth write, in the fog. Updates rebuild only what changed (string keys), and nothing is allocated while a preview stays the same.

- **Edge preview (`setEdgePreview`, `:316`).** Wall, door and window tools, fences and gates.
  - Where valid, it shows the **real built geometry**:
    - `HouseBuilder.build({...world, walls, openings, diagonals}, view, {upper, preview:true, standing: world}, next)` builds the walls, doors and windows as the house would. They stand while walls are down.
    - With walls cut, a door or window put into an existing wall raises the whole straight run either side (`:502-523`).
    - Fences come from `buildFences(..., {hedgeBoxes:true})`.
    - The stretch of wall being replaced is hidden by the cutaway's **wall hole** uniform (`wallHoleFor` / `setWallHole`, `pc/wallHole.ts`).
    - No shadow casting (`:546`). The old preview is swapped only once the new one exists, so there is no gap (`:547-551`).
    - It is keyed by `JSON.stringify([storey, wallMode, edges])` (`:478`).
  - Removals and invalid edges are **films**: a unit box scaled to each edge, one instanced draw per kind (wall `#9FC4FF`/0.45, door `#B07A4A`/0.6, window `#7FE0F2`/0.55, open `#E5484D`/0.5; invalid tints walls, doors and windows `#E5484D`).
    - Diagonal edges: a √2 slab turned ±45°.
    - Heights: fence/gate 1.0, door 2.1, window 1.2 from a 0.9 sill, removal WALL_HEIGHT+0.06; half walls are `HALF_WALL_HEIGHT`.
    - Capacity is 128 and grows; empty draws are disabled (`:330-363`).
- **Paint and Floor tools (`:370-380`).**
  - With a real covering: `HouseBuilder.coverPreview` / `floorPreview` lays the covering's **real material** on the house's `HouseSurfaces` (faces and floors by key; `mergeSurfaces` joins the storeys, `:85`).
  - For the automatic look (0) or with no surfaces: a white or colour film per face (0.012 m thick, 0.078 m off the face, full or half height) or per tile (0.96 m, at y 0.03) (`:582-642`).
- **Garage tool (`:265`):** a film box over the outer faces at `GARAGE_HEIGHT`, plus a door slab 2.4×2.12 on the front side by `rot`. Green `#8CE69A` or red. The door is dropped on sell. Separate draws per colour, because "the colour a draw starts with is the one it keeps" (`:232`).
- **Porch tool (`:239`):** one film box per given box, green or red, capacity 8.
- **Room-score overlay (`setRoomOverlay`, `:383`):** one quad per tile at y 0.025 with per-vertex colours (linearised), alpha 0.45. The arrays grow ×2 and are kept. A custom AABB at the layer origin forces the sort order under the floor film (`:660-663`).
- **Tile grid (`setBuildGrid`, `:424,675`):** a 128 px canvas texture (tile edge 2 px at 1.0, half-tile 2 px at 0.55, quarters 2 px at 0.3), repeated once per tile, with mipmaps and 4× anisotropic filtering (so the fainter lines fade with distance). It draws at opacity 0.22 in pale blue-white, `slopeDepthBias -4`, on one quad scaled to the rect at y 0.03. It is rebuilt only when the rect changes.
- **Hard:**
  - The preview reuses the **house builder and fence builder** to make real geometry on the fly. The new renderer's house mesher must support a "preview" build into a transient buffer region.
  - Wall-hole uniform.
  - Transparent sort order between films, the overlay and the grid (it depends on PC's bucket and AABB sort): make it an explicit draw order.

## 8. Land brush cursor and land debug (`pc/landCursor.ts`, `pc/landDebug.ts`)

- **Cursor (player):** two rings draped over the land: the reach, and the full-strength inner ring (left out when it is ≥ radius-band or ≤ 0).
  - Each ring has 64 segments, as a flat band 0.15 m above the ground.
  - Band width = clamp(radius·0.025, 0.25 (0.12 when the radius is under 2 m), 3).
  - Tone colours: `up #FFD166`, `down #B39DDB`, `water #4FC3F7`, `cover #8BD48B`, `bad #EF5350`, the step-2 use colours (`USE_COLORS`), `erase #ECEFF1` (`:22-32`).
  - Unlit, fogless, cull none. Its layer is the town layer in town mode, else the world layer (`PCR:3927`).
  - The vertex buffer is rewritten in place on every pointer move (a few hundred vertices), the mesh is never culled, and it is a separate material per tone (`:69-84,90-125`).
- **landDebug (dev, `?debug`, `window.__landDebug`):** scripted strokes written into the `Land` heightfield. Each stroke calls `setLand`, `landChanged(rect, done)`, `pickLand` and `setLandBrush` stamp by stamp, and times each stamp (`:56-73`).
  - API: `survey`, `mound`, `pond`, `river`, `paint`, `peak`, `demo(x,z)` (it returns stamp mean and max plus the `land:` perf spans), `settled`, `times`, `pick`, `brush`, `land`.
  - `tools/bench/land.mjs` uses `__landDebug.settled` (`land.mjs:94`).
  - Installed only in `DEV`+debug (`PCR:1085`).

## 9. Save thumbnail and debug screenshot (`pc/thumbnail.ts`, `PCR:4449`)

- **Player:** the save's picture (a JPEG data URL at quality 0.8). It is also the debug report's screenshot at canvas size.
- **How:**
  - It uses its own camera that copies the game camera's pose, fov, near and far, clear colour and **all layers** (ghost and effects included).
  - It renders into its own target **through the game's post chain** (`PostProcessing.attach`: MSAA as the preset sets it, image processing, night grade, Low's FXAA) at the picture's own size, not a downsample (`:6-21,147-170`).
  - The target and chain are made once and resized for other sizes.
  - It draws in the renderer's next frame, before the game camera (priority-1), because WebGPU hands the canvas a new texture each frame.
  - It asks for a frame even behind a full-screen menu (`wantFrame` → `framesRendered(1)`).
  - It calls `shadowsMoved()` so the sun map is refitted for both cameras.
  - The read is recorded at postrender (`colorBuffer.read`), then alpha is forced to 255 and the image encoded through a Canvas2D `toDataURL` (`:189-204`).
  - A request times out after 3 s.
- **WebGL2:** the bottom-up row flip (`:128`).
- **Hard:** in a worker use `copyTextureToBuffer`→`mapAsync` and `OffscreenCanvas.convertToBlob({type:'image/jpeg'})`, then a data URL. The post chain must be re-targetable at any size.

## 10. Sim previews: creator stage and portraits (`render/preview/index.ts`, `studio.ts`, `stage.ts`, `portraits.ts`, `reactions.ts`)

- **Studio (`studio.ts`):**
  - It is a **second PlayCanvas app and device** on its own transparent, multisampled canvas (`createDevice(canvas, forceWebGL, true, true)`, `createSideApp`, `:135-165`).
  - It runs the game's own `Characters` pipeline (same meshes, materials, clips, face rig) from a synthetic snapshot (`LAYOUT`, 16 fields, `:61-73`; `pose()` writes it, `:245-279`).
  - Rows: row 0 is the creator stage; rows 1.. are a portrait batch standing at x=40+3j.
  - Studio lights: key, fill, two rims, sky fill and the sky env at 0.7 (`:472-491`), with no ambient and no skybox. Image processing in the materials uses exposure 1.15 and contrast 1.08 (`pageLook`).
  - Ground: contact-shadow blobs per Sim (instanced, from `characters.update`), plus a frosted platform disc 1.5 m and a key-light shade, all Canvas2D decals with a custom blend: colour over, alphas added (`:332-440`).
  - One `app.render()` draws the stage canvas and the portrait targets together (`:207-213`). `ready()` waits for builds to finish and for the sky env, or 2 s at most (`:240`).
  - The close-up body (`hd.body`) is fetched once per gender and stage, for the stage only (`:296-312`).
  - Rows rebuild together on a structure-key change (`perfTimeAsync 'studio: build'`).
- **Lifetime (`index.ts`):**
  - The app runs only while a stage or portraits need it, and is destroyed 4 s after the last (`RELEASE_AFTER`). `keep(who)` keeps it (game and boot) so that new faces find their shaders compiled (`:1-13,132-199`).
  - The frame loop is a rAF that stops when idle (`:166-185`).
  - Portrait prefetch: the first 8 draw now, the rest 4 per idle moment (`idleMoment`, 2 s timeout); `cancelAhead`.
  - `?debug` exposes `window.__previews`.
- **Stage (`stage.ts`):**
  - The canvas goes inside the host element, with aria-label and tabIndex.
  - Drag turns the Sim, with momentum: velocity decays at 3.5/s, clamped to ±5 rad/s, and a pause over 80 ms kills momentum. Wheel, double-click and `+`/`-` zoom (0 = full body … 1 = face), arrow keys turn.
  - The camera is fixed (FOV 0.46, far 30 m, so portrait Sims stay out of view).
  - Framing blends body to face in log-distance with smoothstep, keeps the bottom 23 % clear for the UI, and eases the head-top height (`:177-207`).
  - Reactions are short performances (`reactions.ts`): clip + face + optional head tilt or slump additive, per trait. A wave turns the Sim to the front. Lip sync comes from `speak(track)`.
  - A `ResizeObserver` follows the host's size, with drawing pixels capped at 2× DPR (`studio.ts:185`).
- **Portraits (`portraits.ts`):**
  - Each portrait is 160 px (`PORTRAIT_PX`). A batch is up to 32 Sims, built at once ("posing two a frame built them all again"). Each is posed still with a friendly face, eye contact with its camera and hands at 0.6.
  - Each slot has its own camera and its **own 4× MSAA 160² target** (`:300-322`), so the next portraits draw while the last read back.
  - Draw rate: 3 settle frames, then 1 draw in the batch's first frame (it compiles the shaders: "~850 ms at boot" otherwise, `:198`), then 8 per frame.
  - Framing: FOV 0.3, a camera angle of 0.28 rad, scaled by head top/1.78.
  - Readback is `read(..., {immediate:true})` from the resolved texture (`:216-256`).
  - An empty draw (coverage ≤ 2 % opaque, sampled every 4th pixel) means the shader was not ready; it retries up to 3 times.
  - The image is un-premultiplied and encoded to WebP at 0.92 (OffscreenCanvas `convertToBlob`) as object URLs.
  - Queue: priority `now` is drawn before `idle`, and an `AbortSignal` withdraws a request.
  - Caches: an in-page LRU of 400 (`CACHE_MAX`), plus Cache Storage `littlelives-portraits-v1` keyed by look key (appearance without height and voice, legacy id, shading) and a faces version (content hashes of the character files) (`:83-91,371-421`).
- **Measured (commit dc4883c41, M3 Pro, Medium/WebGPU):**
  - Step-2 portraits in view: 1.9-4.5 s → 1.3 s.
  - All 118 portraits: 8.1 → 2.6 s.
  - Boot: 16.3 → 10.8 s (no showcase portraits; one face warms the studio, 0.5 s).
- **WebGL2:**
  - `forceWebGL` (`studio.ts:138`).
  - The bottom-up flip (`portraits.ts:230,337`).
  - "Read from the resolved texture because WebGL2 can't read multisampled" (`:219`).
- **Hard:**
  - A separate device per preview should become **one GPUDevice shared with the game**. That needs multiple canvases (stage canvases transferred to the render worker with `transferControlToOffscreen`, each configured on the same device) or render-to-texture plus `ImageBitmap` transfer.
  - The DOM input handlers stay on the main thread and post yaw and zoom.
  - Portraits could be one pass into an **atlas or texture array** with viewports and a single readback.
  - Pipelines made ahead (`createRenderPipelineAsync`) remove the "empty picture" retry, but the coverage check is cheap to keep.
  - Canvas2D decal gradients should become analytic in the shader.
  - The `Characters` pipeline (skinning, face rig, clips, hd body) must be callable for an arbitrary synthetic snapshot.

## 11. Catalog pictures, turntables and colour studio (`render/preview/items.ts`, `itemScene.ts`, `itemStage.ts`)

- **Item pictures (`items.ts`):**
  - A **third PlayCanvas app and device** on a 16 px dummy canvas (`ItemStudio.create`, `:398-404`). It builds each model with the game's `buildModel` (same files and finishes; colours through `painted`; stand-in box `PICTURE_STAND_IN` when the file fails).
  - Camera: **orthographic**, three-quarter view (yaw -0.62, pitch 0.5), framed over the box corners at every angle with 14 % margin, min half-height 0.3 m (`:499-531`).
  - Contact shadow sized to the model's ground box ×1.3 (`:422-426`).
  - It draws into a 4× MSAA target per size (192 thumbs, 320 turntable frames).
  - Turntables are N angles; the model's instance matrix is turned and the shadow moves with it (`:438-454`).
  - Readback uses immediate read, un-premultiply, WebP 0.9 (`:539-566`). Encoding overlaps the build of the next model (`encoded` promise).
  - Queue:
    - `now` requests come in order, then `idle` requests one model per idle moment (`idleMoment(400)`).
    - `holdAhead(true)` in Live pauses idle work and the app is released (commit b6297f6c2: idle pictures had cost about 15 s after a new game, a 200 ms frame, and 14 frames over 33 ms at 3× slow-down on Low; big-world frames were held up 50-200 ms, `types.ts:869-874`).
    - Box pictures (file failed) are handed out again for 30 s and not kept.
    - The turntable LRU holds 24. The app is released after 5 s idle.
  - Cache Storage: `littlelives-item-pictures-v5`, key = shading + model manifest entry (without build) + file content hash + a hash of all material entries and textures; `__APP_VERSION__` when hashes are missing (`:288-347`, commit 7bd5012ec).
  - Every picture waits for textures (8 s at most) and for WebGL2 shader compiles (8 s at most).
- **Item scene (`itemScene.ts`):**
  - Shared product-shot scene: transparent clear, sky env 0.75, key, fill and rim directionals, sky fill (`:218-239`), exposure 1.2 and contrast 1.1.
  - Wind and nature are installed so foliage cards face the camera and sway (still under reduced motion, `:76-81`).
  - `placeModel` makes one instanced, uncullled draw per mesh with `windStill`.
  - `asyncShaders` / `shadersCompiling` are **WebGL2-only** (`:177-195`, `KHR_parallel_shader_compile` hack).
- **Colour studio stage (`itemStage.ts`):**
  - Its own app and device per stage, on a canvas in the host (antialias, alpha).
  - It is live: drag turns (with momentum) and tips (pitch 0.02-1.25), wheel, double-click and keys zoom (0.4-1.5×).
  - It is rebuilt per colour set, and the shown model stays until the new one is ready (latest wins).
  - It plays model clips as in the game (`poseParts`): `idle` loops always, and `use` clips open and hold while `setOpen(true)`. `stageClips` picks them from `motions` (`:385-396`).
  - Framing uses the posed vertices of open parts, not their boxes (a slanted shower's rain, `:264-292`). The model is turned about the middle of its bounds (wall items, `:95`).
  - **Draws only while "restless"** (2 frames after any change, `:294-325`): at rest the GPU is the game's.
- **WebGL2:** `backend`/`?renderer=webgl`, the bottom-up flips, `asyncShaders`, and the `shadersCompiling` loops.
- **Hard:**
  - Ortho camera.
  - The same model/material/wind pipeline outside the world.
  - One shared device: in-game pictures must not stall game frames. Budget them per frame, e.g. one picture per frame in the worker's frame, or use idle frames.

## 12. Bench page (`debug/bench.ts`, `debug/benchFlags.ts`, `debug/benchTime.ts`)

- **Flags (`benchFlags.ts:31-135`):**
  - `bench=<scene>` (`public/bench/<scene>.json.gz`, `bigworld`+`big=`, `options=`, `tile=` 1-6).
  - `quality=low|medium|high`, `hour=`.
  - `cam=orbit|wide|build|dusk|mirror|mirror-still|roam|street|town|over|zoom`.
  - `res=720|1080|1440|2160|auto|1`, `secs`, `warmup`, `cap`, `speed`, `hud=0|game`, `gpu=0`.
  - `at`, `hold`, `radius`, `beta`, `tx`, `tz`, `townCentre`, `over=centre|home`, `walls=up|cutaway|down`, `label`.
  - `?diag=` (works without bench too) is a list of feature switches the new renderer must honour or deliberately drop: `noshadows, noaa, nonature, nowoods, nofarwoods, noflowers, nograss, nolamps, nomirrors, noglass, nonight, noao, noclouds, nolayers, noflow, freeze, albedo, normals, nosims, linear, shaders, notown, notownwoods, noimpostors, notownground, notownbuildings, wholeshadows, nowarm, nobloom` (`:33`).
  - `?world=`, `?code=` are shared with new-game.
- **Camera paths (`bench.ts:51-77,330-362,497-525`):**
  - orbit 24 m/β0.9/40 s, wide 80 m/0.95/90 s.
  - mirror: 4.4 m from the glass, β0.8, swing ±0.2 over 20 s, walls up.
  - street: r22, β1.2.
  - town: the menu's shot.
  - over / zoom: town view at `DEFAULT_ORBIT.beta`, first 2.5 s at the opening distance so the lot becomes the focus; zoom out to `TOWN_MAX` and back over 60 s, in log radius.
  - roam: 12 m/s over an ellipse or hamlet to hamlet, stopping 2 s every 8 s.
  - All of these drive `renderer.setCameraPose` in a `FrameProbe.before`.
- **Measurement (`measure`, `:644-770`):**
  - rAF intervals; CPU frame, update and render from `FrameProbe.after(start, updated, end, counts)`.
  - GPU whole-frame (`counts.gpuMs/gpuFrames`) and per-pass (`renderer.gpuPasses`).
  - Draws and triangles total, shadow and mirror.
  - `benchInfo().passes` gives pixel samples and target bytes.
  - `residentsMs`, `lightingUpdates/s`, `mirrorDraws/s`, sun-map redraws (whole vs moving, and why/by).
  - Long tasks, frames over 33.4 ms with `renderer.building()`, and a scene fingerprint (`meshes, materials, shadowCasters, shadowCasterTriangles, natureInstances, residents, mirrors`).
  - The result goes to `window.__benchResult`, POST `/__debug/bench`, and a panel.
  - GPU `overlapped` flag: when the span exceeds the frame interval, the Metal timestamps are not trustworthy ("bloom chain read ~5.7 ms a pass, 62 ms a frame at 95 fps", `:553-557`).
- **`window.__bench` (BenchApi, `:145-185,382-436`):**
  - `pose(BenchPose)`.
  - `hour(h)` → `setFixedHour` (it waits for the birds).
  - `freeze(on)` → `setFrozen` + speed 0.
  - `settle({limitMs})`: `framesRendered(2)`, the town focus wait, 1.6 s after an hour change, `whenSettled`, `texturesReady`, birds, `framesRendered(3)`.
  - `counts(frames)`, `walls(mode)`, `view()`, `release()`, `reset()`.
  - `idle(on)` → `setActive(!on)`.
  - `load(state)`, `step(ticks)`, `run(frames,{ticks,pose})`, `state()`.
  - It is also installed on any `?debug` page (`installDebugBench`, `:447`).
- **benchTime `run` (`benchTime.ts:235-341`):**
  - Fixed-step playback through `framesOnDemand` / `drawFrame` / `restartClocks` / `restartLife` (renderer API, `types.ts:655-670`).
  - It settles until draws+triangles stay the same and `building()` is empty (`templateBuilds().settled()`).
  - Then it records per-frame draws, shadowDraws, mirrorDraws, triangles, sun still-redraws with their reasons, and late template builds, plus a hash. **The determinism contract:** the same state + pose + frames give the same counts on any machine.
- **Renderer API this needs (keep all of it):** `addFrameProbe`, `FrameCounts` (`types.ts:150-172`), `RenderPassInfo`, `benchInfo()` (`PCR:4335-4415`: engine, backend, GPU adapter info, `timerQuery`, render size, quality incl. mirrors, MSAA and FXAA, `diag`, passes, world dims and areas, street stats, `focusSwitches`, building, and the scene counts listed above plus textures, lights, `lampsLit`, `residentsDrawn`, `mirrorsLive`, `mirrorSpots`, `nightGrade`, shaders and pipelines made), `benchWorld`, `measureGpu(on, who)`, `gpuPasses(reset)`, `setFixedHour`, `setFrozen`, `setCameraPose`, `cameraPose`, `framesRendered`, `whenSettled`, `texturesReady`, `building`, `setActive`, `setGameShot`, `followSim`, `showTown`, `setTownShot`, `townShown`, `stats()` (`RenderStats`, incl. VRAM `tex/geom/total`, `holdStillFrames`, `refreshHz/divisor`, `residentsMs`), `memoryCensus()`.
- **Counters (`pc/gpuTiming.ts`):**
  - `GpuTiming`: WebGPU `timestamp-query` per pass, named by target (`canvas`, `shadow`, `mirrorN`, `scene`, `imageProcessing`, `PCR:4296-4305`). The frame time is the span from the first pass's start to the last pass's end. A 60-frame recent average; spans over 1000 ms are dropped.
  - `DrawCounts`: per-pass-kind draw and triangle counts, installed only while a probe is attached (`PCR:4264-4273`).
  - `ShaderWatch`: shaders and pipelines made; `?diag=shaders` logs each with its phase. **Target: zero made during play.**
  - All of these wrap PlayCanvas 2.23 internals; in the new renderer they are first-class.
- **Hard or new:**
  - With GPU-driven indirect draws, "draw calls" and "triangles" must be redefined. Count indirect commands on the CPU, plus instance and triangle counts read back from the cull compute pass a few frames late. The fingerprint and step-hash then change meaning, so re-baseline every saved result.
  - Timestamps inside passes need `timestamp-query` (pass-level writes are core; inside-pass writes are a separate feature).

## 13. Dev pages on PlayCanvas (`debug/pcStage.ts` and its users)

- **`pcStage.ts`:** a shared stage. Device (WebGPU, or WebGL2 with `?renderer=webgl`), an app without its own loop, world root in game space, game camera on `OrbitControls`, noon sun with a shadow over a fixed square, sky env, lawn, `pageLook`, `installNature`, `DIAG_VIEW_DEFINE` (albedo and normals views), `SunShadows`.
- **`gallery.ts` (`/gallery.html`):**
  - Manifest models in a grid with the game's loader and finishes.
  - Flags: `keys`, `filter`, `cols`, `gap`, `labels`, `pack`, `alpha/beta/radius/target`, `scale=adult|child|all` (residents for scale, up to 64, through `Characters`), `still` (wind dropped), `ground=0`, `far` (far LOD), `camera=game`, `at`.
  - `__gallery.aim(n)`.
- **`clips.ts` + `clipBench.ts` (`/clips.html`):**
  - Every clip of a model played as the game plays it: use clips open, hold and close; `every` repeats; loops; idle; clock hands at one game hour per second; growth stages.
  - Flags: `keys`, `clip`, `t`, `cols`, `colors`, `still`.
  - `__clips.set/play/solo`.
- **`inspect.ts` + `inspectPanel.ts` (`/inspect.html`, the main menu's "Inspect models" in dev):**
  - One model at a time: family list, drag-drop of `.glb`, a panel with triangles, draw calls, meshes (hover to isolate one), parts, clips, the manifest entry, and the `cargo check-glb` report.
  - Timeline, camera presets 1-6, framing F.
  - Overlays: **wireframe W**, posed bounding box B, footprint and wall face P, top disc R, axes A, 1.75 m figure S, far LOD L, lawn G, diag views.
  - Hot-rebuild when `cargo art` rewrites the file. `__inspect.*`.
  - Wireframe and debug line overlays need line-list pipelines in the new renderer.
- **`characters.ts` (`/characters.html`):** resident sheets (bodies, stages, hair, tops, skins, builds, faces/visemes/moods, identity channels, body language walking or standing, sway on or off, close-ups, `hd=1`, `fov`, `skin`, `look=classic`).
- **`poses.ts` (`/poses.html`):** Sims at real furniture through `Characters` with synthetic snapshots (stations, seats, beds, clips, filmstrips, stages, plates).
- **`pcmaterials.ts` (`/pcload.html?scene=materials`):** a material-library check. Road planar UVs, floors, a striped wall following the cutaway (`?walls`, `?hole`), plain finishes matte to chrome in one draw, a glTF adopted, contact shadows, a dug basement (`?dig`), basement out of daylight (`?under`), a windowless room (`?dark`), instanced boxes tinted per instance, `?hour`, `?look=classic`, `?diag`. `window.__result`.
- **`pcload.ts` (`/pcload.html`):** checks the glTF (meshopt) and KTX2 (Basis ETC1S) loaders. `__result`.
- **`previews.ts` (`/previews.html`):** fixed portraits (from seeds) and catalog thumbnails side by side for pixel comparison. `?stage=male|female` shows the creator stage alone (`zoom`, `bald`, `hd=0`), `?ids`, `?count`.
- **Contract:** all of them set `window.__ready` once drawn. `tools/bench/render.mjs --shots --pages` screenshots 37 page configs (`render.mjs:186-235 PAGES`: 11 gallery, clips, 19 characters, 2 poses, 4 previews) on both backends, with `--compare` for pixel diffs. Every page must be ported to the new renderer, or the reference shots are lost.

## 14. Other debug hooks the tools read

| Hook | Source | Used by |
|---|---|---|
| `window.__gameStats()` (`?gpustats`, only with `DEBUG_HOOKS`: dev or a `VITE_BENCH=1` build) = `RenderStats + gpuPasses + simMemoryBytes`; GPU is measured for the whole session | `debug/gameplayStats.ts:15-39`, `game/session.ts:2155` | `gameplay.mjs:614,723,1029`, `room.mjs:186` (`gpuMs`) |
| `window.__memCensus()` = `MemoryCensus`: buffers by kind with CPU copy and GPU bytes, textures' CPU levels, model-file pieces and clips, geometry by owner entity (three levels under the root) | `gameplayStats.ts:42`, `game/host.ts:438`, `pc/memoryCensus.ts` | `gameplay.mjs:622,724` |
| `window.__memtrace(top)` (`?memtrace`, dev) | `debug/memtrace.ts:117` | `gameplay.mjs:626` |
| `window.__perfReport()`: spans, long tasks, missed frames | `debug/perf.ts:185` | `profile.mjs:89`, `loading.mjs`, `gameplay.mjs:1127`, `townShots.mjs` |
| `window.__renderer` (`?debug`) with `RendererDebugHooks`: `objectClips`, `objectMotions`, `objectPoints(id,max)`, `cameraInfo`, `keepRoof`, plus `objectBox` | `PCR:1083`, `types.ts:456-468` | `check.mjs:239,275,297,669,708,802,812,919` |
| `window.__camera(pose?)` → `placeCamera` + `cameraPose()` | `game/session.ts:1259` | `check.mjs`, `land.mjs:129`, `room.mjs:149` |
| `__streetBridges()`, `__streetGap(points)`, `__groundDrawn(points)`, `__samplers()` (WebGL2 texture units, drop it) | `PCR:898-912` | `land.mjs:159,187,404-451` |
| `__birds`, `__birdFly`, `__birdTime` | `pc/birds.ts:156` | dev |
| `__previews` (`?debug`) | `render/preview/index.ts:57` | `previews.ts` |
| `__ready`, `__benchReady`, `__benchResult`, `__bench` | above | `render.mjs:473-611`, `lib/browser.mjs:193-262`, `steps.mjs:60-65`, `keep.mjs` |

- `lib/browser.mjs`: `openBench` waits for `__benchReady`. On kept pages (`keep.mjs`) it calls `__bench.idle(false)` and later `reset()`+`idle(true)`, so `setActive(false)` must truly draw nothing. `step()` iterates `hour`→`pose`→`settle`→fn.
- `lib/build.mjs`: a `VITE_BENCH=1` prod build that keeps the hooks (`debug/hooks.ts`).
- `render.mjs` runs Chromium on the real GPU at 1920×1080, DPR 1. Its matrix is presets × backends (`webgpu,webgl`; the new renderer has no webgl) × scenarios × CPU throttle × diags. It uses `--throughput` (no vsync) and `--shots` poses (play, day, close and town sets) with `diag=freeze&hud=0`.
- `gameplay.mjs`: an end-to-end cold run through the menus (new game, steps 1-5) into steady play, with CDP metrics, RSS by process, memory-infra dumps, worker heaps, and `__memCensus` at collected reads. Flags `--renderer webgl` and `--preset`.
- `profile.mjs`: `?state=…&profile`, collects `__perfReport()`, `--renderer webgl`.
- `steps.mjs`: `__bench.load`/`run` on `--backends webgl,webgpu`.
- For the new renderer: remove the webgl backend options from all four tools, keep every hook name and shape (or version the result schema), and add worker-side counters, since `performance` spans in the render worker must still reach `__perfReport`.

## 15. Adjacent interaction draws (owned by other inventories; listed so nothing is lost)

- `pc/useOverlay.ts`: step 2's zone painting. Cells in their use's colour with edge bands and hatching, tiled meshes rebuilt only around changed cells, a minimum edge width in pixels by camera scale (test `web/tests/useOverlay.test.ts`).
- `pc/townGhosts.ts`: step 2's street, lot and village ghosts. Ribbons, outlines, a bridge's planks, a dimmed veil; one mesh rewritten per call (a few thousand vertices, under 2 ms); minimum pixel widths.
- The overview's `LotHighlight` and `buildingAt` card and pin.
- The selection ring (§5).

## 16. Tests in `web/tests` that touch `render/pc` (or `render/preview`)

They run on PlayCanvas's **null device** (no GPU) or test pure logic in `render/pc` modules. Every one must be re-homed: rewritten against the new renderer's CPU-side logic, or kept where they test `render/shared`.

- **Import `render/pc/engine` (null-device engine tests, rewrite):**
  - `carShadowMap` (cars redraw the sun map only when they cast into it).
  - `containerReload` (a second glTF load on the same app).
  - `finishes` (plain finish roughness and metalness through the vertex-colour alpha, `encodeFinish`).
  - `gateSwing` (a gate leaf's span-only upload, the box made once, regrounding).
  - `grassUpload` (dirty-rect texture upload of the lawn mask).
  - `heldFrames` (hold, settle, motion rates).
  - `instancesBox` (an instanced world box not recomputed per frame; it was 0.19 ms a frame on Low).
  - `lampChanges` (only fades that change something drawn are reported).
  - `meshCpuCopy` (static meshes drop their CPU copy and the VRAM accounting follows).
  - `rightHand` (traffic side through the world-root mirror).
  - `shadowSquare` (sun square redraw only when something in it moved).
  - `signalHeads` (glow writes without ground lookups).
  - `terrainTiles` (3 LODs per ground tile; ~40 MB leak guard).
  - `useOverlay`.
- **Import `render/pc/shaders/*` (WGSL/GLSL source logic):**
  - `landVeil` (`pc/shaders/fog`: the haze veil at the land's edge).
  - `wallCut` (`pc/shaders/cutaway`: hidden wall parts collapse to a point).
- **Dynamic import of `render/pc` modules with `mock.module`:**
  - `mirrorsDue` (`pc/mirrors`: a held reflection is redrawn when someone enters its view; `mirrorPeriod`).
  - `neighbourGlass` (`pc/street` `paneData` / `concatMeshData`).
  - `residentProps` (`pc/residentProps`: only rows holding a prop are uploaded).
- **Name `render/pc` in their docs but import only `render/shared` (safe if `shared/` stays):** `carRows`, `carWay`, `farNear`, `landSurface`, `signals`, `skyMap`.
- **Preview:**
  - `portraitQueue` (`render/preview/portraits` with a stand-in studio: on-screen first, abort drops, a batch built together).
  - `buildFx` (`render/shared/buildFx` ParticleSim against the Babylon fixtures).
- **Browser checks outside `web/tests`:** `tools/bench/check.mjs` (through `__renderer` hooks) and the `render.mjs --shots` pixel baselines.

## 17. Summary of what is hard on raw wgpu here

1. Synchronous picking and projection from the main thread when the renderer lives in a worker. This needs SAB mirrors of the camera, pick boxes, heads and heightfield.
2. The over layer (depth cleared mid-frame, still lit by the world's clustered lights) and the "no depth test, drawn last" handles. Make the ordering explicit; there is no PlayCanvas bucket or AABB sorting to rely on.
3. Build previews that call the house and fence builders for transient real geometry, plus the wall-hole uniform.
4. Three extra PlayCanvas apps and devices today (Sim studio, item pictures, each colour-studio stage) should fold into one shared GPUDevice with several canvases (OffscreenCanvas transfer), with GPU budgeting so pictures never stall game frames.
5. Readbacks (thumbnail, portraits, item pictures) through `mapAsync`, with encoding through OffscreenCanvas in the worker. Canvas2D textures should become analytic shaders.
6. Bench counters under GPU-driven rendering: redefine draws and triangles, use timestamp queries per pass, a pipeline-creation counter (zero in play), VRAM accounting, deterministic step counts, and port every dev page so the 37 reference shot sets survive.
