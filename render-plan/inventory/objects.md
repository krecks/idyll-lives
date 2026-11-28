# Inventory: objects, residents, vehicles, birds and model assets

Scope: `web/src/render/pc/` models, lotContents, house, items, characters (+ characterMaterial where needed), poseTexture,
instancing, cars, vehicles, birds, parkedRides, residentProps, heldFrames, objectMotion, tableTuck, wallHole, loaders,
container, templateCache, meshes, meshBuffers, internals, parallelPipelines, memoryCensus; and `render/shared/`
characters/, modelEntry, modelFiles, modelParts, modelClips, gltfAccessors, house, walls, doors, cars, parked, birds,
objectMotion, templateCache. Paths below are relative to `web/src/render/` unless they start with `web/`, `crates/`, `docs/`.
"pc-only" = PlayCanvas glue that goes; "shared" = engine-neutral TS whose logic must be kept (port to Rust or keep as is).

Conventions everywhere: game space is left-handed, y up, residents face +z; matrices are 16 floats column-major,
translation at 12/13/14 (`shared/math.ts`). PlayCanvas draws everything under a world root mirrored in z
(`pc/instancing.ts:5-8`, `pc/models.ts:18-31`), so every material carries `GAME_FRONT_FACE`. A new renderer can work in
game space directly (handedness in the projection) and drop the mirror, the winding flips (`flipFaces`,
`pc/models.ts:1129-1135`) and the `__root__` trick (`pc/models.ts:679-680`); the geometry must come out identical.

---

## 1. Asset formats (what arrives on the wire)

| Asset | Source format | Production format | Decoder today | Notes |
|---|---|---|---|---|
| Object / item / prop / bird / plant / ride models | `.glb` from artkit (Rust generator, `crates/art*`), 843 files, 101 MB raw in `web/public/assets`, 126 of them `*.far.glb` | `KHR_mesh_quantization` (pos 14 bit, normals 10, UV 12, COLOR_0 8 bit) + `EXT_meshopt_compression` on every buffer view; animations stay float (`crates/tools/src/assets/model/mod.rs:1-17`) | meshoptimizer JS decoder on 2 workers via PlayCanvas buffer-view hook (`pc/loaders.ts:16-31,56-66`) | Models carry **no images** (checked: a sample glb has 0 images; the encoder skips models with images, skins, morphs, `model/mod.rs:16`). Colour = file material base colour or a game finish; COLOR_0 = baked crease shading grey (artkit `shade`, `shared/modelParts.ts:961-969`). |
| Textures (finishes, sky, env) | jpg/png | KTX2 Basis ETC1S with mips (`crates/tools/src/assets.rs:9`) | PlayCanvas Basis transcoder, 2 workers, lazy (`pc/loaders.ts:35-40`) | Owned by the materials inventory; models only reference finishes by name. |
| Residents | `rig.json` v5 + binaries from `cargo characters` (`crates/tools/src/characters`, `docs/characters-format.md`) | binaries gzipped (`assets.rs:11`), browser inflates | own loader `shared/characters/data.ts:359-380` | 33 bones (31 in clips + 2 eyes), int16 fields/tone/stage deltas (scales 4000/4000/5000), half-float morphs, int16-normalised quaternion clips (`data.ts:149-160`). Close-up `hd.body` in its own files, fetched only where drawn (`data.ts:287`, commit eef0eb61e). Play fetches 3.85 MB, 1.29 MB gzipped for the body deltas (`docs/characters-format.md:149`). |
| Cars, wheels, taxis, house, street props | none: generated in TS at runtime (`shared/cars.ts` `paintCar` `:266`, `shared/house.ts` `HousePlanner`) | — | — | Plain-finish vertex-coloured `Geo` meshes (`pc/meshes.ts:26-39`). |

`optimizedUrl()` picks the compressed copy when the build has one (`pc/models.ts:631-639`); dev serves sources.
glTF is read by our own code, not PlayCanvas meshes: `skipMeshes`, skins stripped, buffer views captured as decoded
(`pc/container.ts:33-91`); accessors read through typed arrays where aligned, DataView otherwise, normalised ints to
floats, indices to u32 (`shared/gltfAccessors.ts:1-6`). Only TRIANGLES mode, only POSITION/NORMAL/TEXCOORD_0/COLOR_0/
TANGENT; missing normals computed (`pc/models.ts:820-849`).
**Rebuild in Rust:** `gltf` crate (or hand parser: we read a tiny subset) + `meshopt` decode + quantised attribute
dequantisation; Basis transcode in wasm (target BC7/ETC2/ASTC by adapter feature). Must wait for *all* views
(Firefox bug that drew boxes, commit 6ada11442, `container.ts:36-41`).

---

## 2. Model file cache and loading policy — `shared/modelFiles.ts`, `pc/models.ts:467-627`

- Player: things appear as their files stream in; a missing/failed file shows a grey stand-in box (placed objects,
  items, props, catalog pictures) or nothing (landscape, foliage, kerb props, marker) and is replaced when it arrives.
- `ModelFiles<F>`: each URL imported once; failed import not kept (next build retries); background retries after
  5 s, 30 s, 120 s, restarted when the browser comes online (`modelFiles.ts:15-20`); `onArrived` listeners rebuild
  (`models.ts:599-609`, `retell` for builds that were in flight).
- **Max 3 imports at once**, build-wanted (`now`, `foreground()`) before background (`modelFiles.ts:25-31`,
  `models.ts:636-639`): bounds peak memory when a town asks for hundreds of files.
- **Idle LRU of 96 files** nobody uses; older evicted (decoded pieces + clips); textures/material copies released
  10 s after the last template lets go (`modelFiles.ts:22-23`, `models.ts:532-553`).
- `importAhead` parses files in idle moments (`models.ts:559-563`); `modelFilesSettled` for the bench.
- A file is read once into `LoadedFile`: every primitive baked into model space at rest (node hierarchy flattened,
  `models.ts:768-807`), its moving parts (nodes any animation moves, each with everything below it), its clips sampled,
  every named node's rest matrix, its materials. Every build (lot, town, held copy, catalog picture, resized) copies
  geometry, shares materials (`models.ts:469-473`).
- Parts "grown from nothing" (scaled ~0 at rest: water, flames) bake flat; their normals/UVs come from the clip's
  largest pose (`FilePiece.full`, `restNormals`) and their meshes get `windStill` (`models.ts:752-766,797-804,1144-1145`).
- **Memory optimisation:** GPU-only meshes; CPU vertex copies are not kept — `readMesh` re-runs the whole build without
  uploading to get vertices back (`models.ts:399-462,1043-1074`), cached for one task (`readBack`). Readers: resident
  props, selection marker, Low merged shadows, table tuck, item stage framing, dev tools, birds' roof ridge.
  Measured: `gpuOnly` everywhere took copies held 246→43 MB (village), 369→82 MB (Big), array buffers 550→354 MB,
  948→651 MB (commit 2b56661b5). Fewer file copies while reading: 1,513→1,480 MB large typed arrays (commit dcfd2d173).
- Census for the bench: files, piece bytes, clip bytes (`models.ts:576-587`); `pc/memoryCensus.ts` walks device
  buffers/textures/scene owners (pc-only, rewrite as allocator stats).
**Hard on wgpu:** none conceptually; but keep a CPU-side geometry source (Rust can keep the decoded file or regenerate)
because ~6 systems read model vertices back (§4).

---

## 3. Template build — `pc/models.ts:186-1197`, `shared/modelEntry.ts`, `shared/modelParts.ts`

A *template* = list of meshes in model space + material per mesh + metadata; whoever draws it instances each mesh
(one draw per mesh however many copies). Built per key: model × player resize × player paint (`lotContents.ts:677-688`).

What a build does (all must survive):
- **Entry placement** `scale`, `rotationY`, `offset`, or `fit` (exact metres, `align: centre|back`) (`modelEntry.ts:236-246`,
  `modelParts.ts:886`, `models.ts:1080-1094`).
- **Material overrides** by glTF material name or `*`: `finish` (swap to game finish `material.finish.*` + colour,
  own roughness/metallic), `color` multiplier (sRGB×sRGB as linear product), `roughness`, `metallic`, `hide`,
  `mirror: front|back`, `glow: #hex`, `screen` (`modelEntry.ts:67-90`). Names may carry finish `stone@matte` and tint
  slot `tunic#body` (`modelEntry.ts:217-230`).
- **Player paint**: `painted()` rewrites overrides for paintable slots (`modelEntry.ts:180-198`).
- **Primitive parts** (`ModelExtras.parts`): box/rounded box, cylinder/cone, sphere, capsule, torus, icosphere, lathe
  profile, lumpy blob; ports of Babylon builders, vertex-exact with fixtures (`modelParts.ts:1-27,186-600`); metre-scale
  box-projected UVs (`boxProjectUVs :626`); lod 1 = reduced tessellation.
- **Merge per (tint slot, finish, bone)** into one mesh each; all *untextured opaque* finishes share ONE material with
  roughness/metalness encoded in the vertex alpha (`encodeFinish`) (`models.ts:313-378`) → one draw per distinct
  textured finish + one for all plain ones. File materials: one mesh per file material (`models.ts:1115-1142`).
- **Restyled file pieces** become finish geometry: re-wound by normals, file UVs kept for textured finishes else
  box-projected, colour × baked shading^(1/2.2) (`modelParts.ts:936-972`).
- **Player resize**: piecewise map per axis (edge bands 0.35 m keep thickness, middle stretches; everything above 40 %
  height rises by `tall`; ceiling things grow down), normals by inverse slope; pivots of moving parts follow; clips
  rebased (`modelParts.ts:817-871`, `models.ts:1096-1104,1199-1231`).
- **Moving parts**: still body (part -1) and each moving part get meshes of their own (`models.ts:1106-1149`);
  `motion = {parts per mesh, clips, names, rests}`; `BuildOptions.parts` makes named nodes parts without clips (birds,
  bike wheels) (`models.ts:248-265`).
- **Mirrors**: faces of `mirror` pieces/parts → `MirrorSurface` (per moving part too) for the mirrors pass (`:1154-1161`).
- **Glows**: copy of glowing faces in glow colour, per moving part (or per material with `glowApart`: traffic-light
  lenses), flagged `screen` if material matches /screen|crt|projection/ (`:1162-1179`). Glow material: unlit, emissive ×
  vertex colour × per-instance colour, `vertexColorGamma`, **additive, no depth write, depth bias −4 steps, slope 0**
  (slope bias pulled coals through a shut grill lid), both faces, no fog (`:1233-1268`); per-instance copy with
  `INSTANCE_COLOR` (`glowByInstance :1270-1293`).
- **Contact shadow shape** (`contact: true` for floor/surface layers): alpha footprint from geometry at rest, cached
  per file × model × resize (`:267-281`, `shared/contactShadow.ts`).
- Metadata: height, bottom (wall/ceiling things), floor outline for picking (`ModelTemplate :87-123`).
- **Stand-in box** shaped by layer: floor block 80 %, rug mat, surface block, wall panel at 1.2 m on the wall face,
  ceiling block, item 10 cm cube (`models.ts:286-311`, `ITEM_STAND_IN modelEntry.ts:26`).
- `lod: 1` / `far: true` load `entry.far` (no moving parts); falls back to full (`models.ts:213-246`).
- Warnings once per file (`warnedFiles`).
- Index format: u16 when ≤65535 vertices else u32 (`models.ts:384-397`).
- **Clips** sampled at read time at `CLIP_RATE` 60/s (2× the 30/s key rate: a fast door shrank 1.7 % between samples at
  30, 0.4 % at 60) as per-part 4×4 pose matrices relative to rest; cubic splines read at keys as linear; nested parts
  carry with parents (`models.ts:930-962`, `shared/modelClips.ts:22-27`). Playback blends matrices linearly
  (`clipPose :34-47`); several clips on one part multiply deepest first, growth first (`partPose :59-85`).
**Hard on wgpu:** nothing GPU-hard; it's a big CPU port (TS→Rust) with vertex-exact tests (`web/tests/modelParts.test.ts`).
Opportunity: the "one material per textured finish" split exists because PlayCanvas binds per material; with bindless-ish
texture arrays + a material index per vertex/instance, all of a template's meshes (except blend modes) can be one draw.

## 4. Instanced drawing — `pc/instancing.ts` (pc-only, core idea must survive)

- One PlayCanvas draw per mesh; per-instance interleaved vertex buffer: mat4 (ATTR11/12/14/15) + optional streams:
  `INSTANCE_COLOR` vec4 (glow strength, car paint), `ATLAS_TILE` vec4 (contact-shadow atlas tile), `RESIDENT_ROW` float,
  `BLANKET_EXT` vec2 + `BLANKET_TINT` vec3, wind (`:10-18`, `characterMaterial.ts:46-62`).
- Buffer grows by doubling, CPU copy written in place, `update()` uploads only `count*stride` (`:148-163,230-236`);
  created on GPU at once so warm-up draws have it (`:155`, commit 54ee8ad15).
- Culling: whole-draw AABB over all copies (8 corners × each copy) recomputed on `update(bounds=true)`; skip with
  `bounds=false` for copies that stay put (fan blades) (`:243-291`); custom `_updateAabbFunc` so the world box is only
  recomputed when the box or entity moves: saved 0.08 ms/frame Low, 0.19 ms with 518 woods draws (`:278-280`).
  `cull:false` for things spread over the lot (residents, birds, props, quilts, ring).
- **Hidden copy = matrix with zero 3×3 (w=1) or all-zero** (`m[15]==0` skipped in bounds) (`:254-255`,
  `lotContents.ts` `hideRidden`, `cutWallItems`).
- `castKeyed` + `castKey()`: FNV hash of the copies inside the sun map's square (x,z,yaw elements 0,2,12,13,14),
  cached until a write; lets the sun map keep its still-caster picture when a parked car/bike elsewhere changes
  (`:54-59,196-211`, `shared/parked.ts:36-69`, commits 762ed68fc, 925d2eee5).
- `instancesOf(mesh)` registry to hide a stale template's draws (`:62-68`, `pc/templateCache.ts`).
**New renderer:** this becomes the core GPU-driven path: one big instance storage buffer (per-instance: mat3x4 + packed
extras: colour, atlas tile, resident row, flags), per-instance compute frustum/shadow-square culling, indirect draws
with base vertex/first index into a shared mega vertex/index buffer. Note WebGPU core has **no multi-draw-indirect**
(Chrome experimental feature only): still one `drawIndexedIndirect` per (mesh, pipeline), but no rebinding between
them. Hidden-by-zero-matrix must be honoured by the cull compute. Per-copy cull replaces per-draw AABB.

## 5. Lot contents (placed objects) — `pc/lotContents.ts` (shared logic inside pc file: port it)

Player: furniture, appliances, decor, plants on the viewed lot, storeys up to the one in view (+ stairs down into a
basement stairwell), with moving parts, glow, contact shadows, mirrors, chairs pulled to tables, things hidden with
their wall in cutaway, bikes hidden while ridden, props resting on objects (phone receiver).

- **Build (`buildObjects :787-975`)**: filter by storey shown, in view, not in a closed flat; group by def × model ×
  resize × paint → one template each; templates built sequentially with `hooks.pace()` between (frame pacing behind a
  turn) (`:801-813`); **prebuild** builds missing templates a frame at a time before the world swap (`:1167-1180`).
  Per object matrix = compose(size, yaw = rot·90° + turn° + placement variation, centre, y0 = storey·2.8 m + lift).
  Placement variation (`vary`): hash of tile → turn and size (`modelEntry.ts:248-258`).
- Per template mesh one `Instances`, kept across builds (`drawsOf :767-785`); unused draws set to 0 count & disabled,
  templates kept (`:950-958`); painted templates disposed when unused (`retireTemplates :1115-1132`).
- **Moving parts** draw from per-part matrix buffers; at rest = body matrix (`:845-848,911`). See §6.
- **Picking box** from template outline turned by yaw, clamped to tiles; surface things by a disc 1.2×radius; held-open
  things by whole tiles (`pickBox :695-732`); `patch()` updates pick boxes + motion without rebuild when only
  clip/crop state changed (`:1134-1154`); `objectPoints` dev readback (`:1461-1476`).
- **Wall things** carry cutaway bits (wall's both sides + facing) (`wallCutBits :734-757`); `cutWallItems` hides them by
  zero-scaling when their wall drops, restores saved matrix (`:1246-1270`).
- **Things on tops** know their host (moved with it in build mode) (`:829-834`).
- **Glows (`applyGlow :1323-1359`)**: per instance strength = (dark room ? 1 : lamps level) × lamp fade or room lights;
  light-fitting glass × `LAMP_GLASS` (× night/day exposure ratio in dark rooms); draw disabled when nothing lit; upload
  only on change, compared as float32 (`setGlow :182-194`). **Screens** lit only while a resident uses the object
  (scan of snapshot sim rows' action/object, `animateScreens :1413-1433`), flicker 0.9–1 two sines unless reduced
  motion (`:1361-1386`). **Fires** flicker 0.86–1 from three sines 2.1/7.7/17.3 rad/s phase by id, only while flames sway
  (near camera, not Low, not reduced motion) (`:166-180,1388-1411`). Flicker clock stops while paused (held frames).
  Candles' night clip only while room lights on (`setUnlit :959-963`).
- **Contact shadows (`buildContactShadows :976-1039`)**: one instanced draw of a unit quad for all objects; each copy
  reads its tile of a per-world **R8 atlas of shape alphas** (no mips: tiles would bleed) via `ATLAS_TILE`; atlas kept
  if shapes unchanged; lifted 18 mm; material unlit black, alpha blend, no depth write, slope bias −3, no cull
  (`:1547-1586`). Objects without shape get a zero quad.
- **Rest props (`REST_PROPS`)**: e.g. phone receiver on its hook, one instanced draw per prop mesh, hidden per object
  while a resident holds it (`:1041-1113`).
- **Chairs pulled up** (`pullChairs :1280-1309`): residents call each frame with per-chair distance; matrix shifted
  along facing; shadows redrawn at the shadow rate. Tables' geometry read back (`pc/tableTuck.ts`, `readMesh`) to know
  what is in front of the seat (`shared/tableTuck.ts`).
- **Ridden bikes/scooters** hidden where they stand (zero scale), kept across builds (`hideRidden :1483-1514`).
- **Shadows**: every template mesh casts the sun's shadow; moving parts that cast make their motion redraw the map
  (`movingCasters`, `hooks.partsMoved`) (`:924-929,1443`). **Low** (`mergedObjectShadows`): opaque bodies cast from a
  merged game-space mesh baked by `pc/objectShadows.ts` (chunks of ≤ 65k vertices: 8–9 shadow draws for a big lot of
  ~260k vertices; a moved copy re-uploads only its chunk; was 3 MB/frame and >100 ms hitches; batched upload after
  cutaway saved 9–12 ms, commit 41183b285); see-through things cast from own copies; moving parts don't cast on Low
  (`:913-923`). **Lamp shadows**: all models' draws except lamps that can cast themselves (would shadow their own
  light, `lampCasts`) (`:758-765,903-905`).
- Mirrors list per instance/moving part (`:879-882`); seat→table map and ride/loop phase for residents (`:1272-1321`).
- Landscape/sky/clouds/grass also live in this file (`:335-655`): **other inventory (nature)**.
- Quality: Low merged shadows; `ambientRange` 0/40/60 m Low/Med/High; fire sway not on Low.
**Hard on wgpu:** the additive glow pass with constant depth bias (pipeline per bias); per-copy atlas sampling (just a
storage field); matrix rewrites per frame for chairs/hidden things → write into instance storage buffer ranges
(`queue.writeBuffer` of dirty ranges). Merged Low shadow caster becomes unnecessary if shadow pass is GPU-culled
instancing — but keep the *effect* (one cheap pass) and the "only redraw shadow map when a caster in the square moved"
policy.

## 6. Object motion — `shared/objectMotion.ts` (shared), `pc/objectMotion.ts` (glue)

Player: fridge doors open while used, wall bed folds down, curtains drawn at night/when shut, coop hatch at night,
washer drum spins while running, rocking chair/swing rocks (and carries its sitter), crops show growth stage and
rustle, ceiling fans turn with the lamp, fountains run, fire flames lean and sway, clock hands show game time,
phone-box door lets the caller out, net swish after a shot (`objectMotion.ts:1-30`, `modelEntry.ts:92-178`).
- Clip kinds: `uses` (by interaction id or animation tag, with `hold`, `delay`, `every`, `slot`, `out`, `over` ±1 =
  progress-driven), `loops`, `open`, `idle` (ambient), `night`, `growth`, `ride`, `running`, `burn`, `clock{hour,minute,at}`.
- Time = residents' animation time (stops paused, up to 2.5× at speed, `gameSpeed.ts`).
- Ambient clips only within `ambientRange` (0 Low / 40 / 60 m), no shadow redraw for them; 94 ambient things on a lot:
  0.09 ms CPU, +0.15–0.3 ms frame (M3 Pro); 0.2–0.35 / +0.4–0.6 ms at 4× CPU throttle (`quality.ts` `ambientRange` doc).
  Clocks set each game minute (each 5 on Low) within max(ambientRange, CLOCK_RANGE) (`objectMotion.ts:151-153,658-668`).
- Writes: per instance, each part's matrix = pose × placement into the part's buffer; many instances of a model
  uploaded once per frame (`pc/objectMotion.ts:24-46`); `update` returns moved (shadows redraw) vs ambient (not).
**New renderer:** could evaluate clip poses on GPU (pose table in storage, per-instance clip time), but the CPU cost is
already tiny; simplest is CPU poses → dirty-range writes. Keep the moved/ambient split for the shadow cache.

## 7. Items (food, dishes) — `pc/items.ts`

Player: pots, plates, dirty plates, food on tables/counters/floors; spoiled food shows a grey-green mould film; items
in a fridge (`stored`) not drawn; pick boxes ≥ 0.3 m (`items.ts:1-11,51-52`).
- Rebuilt on every sim item change (generation counter guards async): one instanced draw per item-template mesh,
  matrices compose(yaw, x, storey·h + y, z) (`:134-191`). Mould = one instanced flattened sphere (6 segments) draw,
  colour (0.42,0.5,0.32) opacity 0.85 blended, no shadows, at 85 % of item height, radius 1.4×half pick (`:76-86,178-186`).
- Generated (no-file) item models of other lots built ahead in idle moments (`buildElsewhere :203-219`).
- Stand-in 10 cm block when missing; rebuilt on file arrival.
**Hard:** nothing; fits the shared instance buffer.

## 8. Residents — `shared/characters/*` (shared, ~11k lines, keep), `pc/characters.ts`, `pc/characterMaterial.ts`, `pc/poseTexture.ts`

Player: up to 1,024 characters (768 sims + 256 staff, `core/snapshot.ts:170`) animated: idle variations, walk with
speed-matched gait and stride/foot pinning, turns, sit fitted to each seat, lie in beds under quilts, curl on sofas
under throws, crib babies, cuddles, talk/listen/laugh/argue/fight/hug/kiss, object uses and cooking steps, carrying,
props in hands, riding bikes/scooters/cars, face expressions + visemes lip-sync + blinks + eye contact/camera glances,
hair and hem secondary motion, clothes painted on the body by shader with shells only where silhouette needs them
(`residents.ts:1-41`, `docs/characters-format.md`).

GPU model (must survive, it's already GPU-driven):
- **Pose texture**: RGBA32F, nearest, no mips, one row per character; row = 33 bones × 3 texels (affine 3×4) + 11
  appearance texels + 20 morph texels (12 expression pairs, 8 identity) = 130 texels → 130×1024×16 B ≈ 2.1 MB
  (`layout.ts:1-62`, `residents.ts:555-558`). Appearance texels: skin/top/bottom/hair/shoe/eye colours, sleeve/hem/
  neckline/waist/leg cuts, shirt-under-jacket code, age creases, seat shape blend, looseness, shell flags, hair & hem
  sway lag vectors (`layout.ts:5-35`). Bone = 3 texels and zero-weight bones skipped: 3–12 texel reads per vertex not 16
  (commit 457f4fe81).
- **Upload**: only rows that changed (row compared to last uploaded copy), in bands merged across gaps ≤ 8 rows
  (`UPLOAD_GAP`), via `GPUQueue.writeTexture` from an offset into the CPU copy, no allocations; none while paused
  (`residents.ts:4654-4689`, `poseTexture.ts:41-84,121-126`, commit 89d0ea819).
- **Morph texture**: RGBA16F, all face morph blocks of the set; per part block header (channel → slot) then per
  channel×slot position + normal delta texels; added on GPU before skinning; replaced by a larger copy when the close-up
  body loads (`data.ts:46-68`, `characterMaterial.ts:138-143`, `view.ts:54-58`). Shader stops at first unused pair
  (commit 8293805c7); faces < 3 px skip morphs (`parts.ts:127-128`).
- **Meshes**: one mesh per (body, part): body, lod.body, eyes, brows, lashes, teeth, tongue, each hair style + its
  wisps, garment shells `top.*`, `bottom.*`, `shoes.*`, `lod.*` shells, cut shells `bottom.trousers` (824 tris) and
  `top.long` (~1.2k) that the shader cuts to each resident's garment (`parts.ts:1-80`, `docs/characters-format.md:120-154`).
  Interleaved 80-byte vertex: pos, normal (f32×3), joints u8×4, weights unorm8×4, fields/morph/tone f32×4
  (`characterMaterial.ts:46-52,74-96`). Body ~4.8k skin tris (5.9k with face), lod.body cage ~1.3k, hair ≤ 7.4k, wisps
  ≤ 600 (`parts.ts:85-95`, doc).
- **Draw**: each part = one instanced draw for everyone wearing it; per instance identity matrix + `RESIDENT_ROW`
  (bones carry placement), never culled (`characters.ts:138-158`). Rows lists rewritten per frame by LOD/face detail
  (`partRows`, `RowChange 'rows'|'new'`), the always-drawn parts and shadow copies only when who's drawn/clothes change
  (`view.ts:36-80`, commit 74364b205).
- **Surfaces / materials** (one per surface, shared by all bodies): body, cloth, cut, hair, wisp, brow, lash, mouth,
  eye (`parts.ts:52-76`); shadow variants without morphs, out of the lit library (switching look never recompiles them)
  (`characterMaterial.ts:16-22`). Shader `pc/shaders/character.ts` (1,182 lines, GLSL+WGSL): skinning, morphs, cloth
  ease, cuts, shells, sway, wisp opacity fade 4→7 px — **shader inventory owns details**.
- **LOD** by projected px per 5 cm of face at a fixed 1080 px reference: low-detail body/shells below 1.8 px, back above
  2.4 px (hysteresis; default 24 m camera ≈ 3.1 px) (`parts.ts:81-101`); teeth/tongue ≥ 8 px, lashes ≥ 3, brows ≥ 2,
  wisps 4–7 px (`parts.ts:112-126`). Pose LOD: below 6/7 px posed in full every 2nd frame, every 4th under half that,
  staggered by row, ≤ 0.25 s lag, fingers left in fists; between, `carryPose` translates the last pose: 60 far residents
  0.17–0.24 → 0.07 ms/frame (`residents.ts:154-159`, `parts.ts:102-111`, commit 10679d49e). Paused frames re-use poses
  (`stillKey`, commit fa763fd14). Life-stage bodies loaded on first need (`loadStage`).
- **Shadows**: shadow-only copies of lod.body + lod shells on the shadow-only layer cast into the sun map (never seen
  by a camera); full meshes cast only for sets without lod parts (`castFrom`) (`characters.ts:14-16,198-206`). Only
  residents that may cast into the map's square (or on the viewed lot, whose lamps cast) are in shadow rows (commit
  5f7dd5e31); the sun map redraws for poses only if a posed resident is in its square (`residents.ts:4683-4687`); a
  pose-only redraw draws residents + moving parts + car wheels over the cached still-caster picture
  (`PlayCanvasRenderer.ts:981-986`). Low: `characterShadows` off (−38 shadow draws in the village orbit,
  `quality.ts:136-139`). Lamp shadows include residents (`shadowCasters`).
- **Contact shadow blob** per resident: one instanced draw of a 64 px radial-gradient quad, capacity 1,024, none past
  40 m off the viewed lot (`PlayCanvasRenderer.ts:289-290,989-990`, `lotContents.ts:1590-1620`).
- **Quilts**: one mesh per body (height field draped over the CPU-skinned lying pose, `blanket.ts:1-30`), instanced per
  sleeper with matrix + `BLANKET_EXT` (stretch past toes, fold) + `BLANKET_TINT`; material with a canvas texture
  (`characters.ts:208-256`, `characterMaterial.ts:357-421`).
- **Selection ring**: 256 px canvas radial ring, emissive #7BE38A, alpha blend, slope bias −4, on the blob quad,
  hidden when matrix is all zeros (`characters.ts:258-306`).
- **Props in hands** (`pc/residentProps.ts`): carried items, station tools, an object's moving part held (guitar, mop,
  `<model>#<part>@<colours>` re-baked into the part's own frame via readMesh), or named nodes as they stand
  (`#node:` bike wheels/cranks, pivot kept); per prop one instanced draw per mesh with 1,024 matrix slots, only holders
  packed and uploaded (commit 067014303) (`residentProps.ts:64-78,86-154`). Props cast no shadows.
- **Mirrors** draw only residents the glass shows: per-pass row filter, 16 rows per float component bitmask
  (`characters.ts:385-411`, `residentRowFilter characterMaterial.ts:205-211`).
- Camera for detail: position, render height, vertical fov (NaN for ortho) (`characters.ts:328-339`).
- Residents ride: in a car rigidly where it's drawn (`cars.ts` `ride`), on bikes/scooters drawn under them with turning
  wheels and pedalling cranks (`shared/characters/vehicles.ts:1-40`), on moving seats (`lot.ride`, `loopPhase`).
- CPU side per frame: clip sampling (int16 quats, `pose.ts`), crossfades ~0.25 s, retarget, IK, look-at, faces, sway
  (closed-form damped springs, frame-rate independent, dead band so still residents upload nothing, `sway.ts:1-25`),
  props, quilts; **no allocations per frame** (`residents.ts:24`).
- Residents in a big world: hidden while the sim catches them up (`REVEAL_MS` 250, `residents.ts:169-174`);
  `residentRadius` 90/140/200 m Low/Med/High outdoors (`quality.ts:175-180`).
**Hard on wgpu:** (1) pose texture → storage buffer (`array<vec4f>`) is simpler and faster than a float texture; a
compute pass could also do skinning once per frame into a shared vertex buffer reused by main, shadow and mirror passes
(today each pass re-skins). (2) 9+ surface shaders with GLSL/WGSL chunk patching of PlayCanvas standard material — must
be rewritten as our own WGSL with the same lighting (`MaterialLibrary.adopt`: soft look, lamps, basements, fog, diag
views). (3) The sharing with the sim worker: the sim snapshot already arrives in a `SharedArrayBuffer`
(`core/bridge.ts:174`); posing is TS today — port to Rust in the render worker to write pose rows straight into the
GPU upload staging. (4) Row-filter per pass and LOD row lists → per-pass compute compaction of instance lists.

## 9. Cars and taxis — `pc/cars.ts`, `pc/vehicles.ts`, `shared/cars.ts`, `shared/carWay.ts`

Player: households' cars parked on driveways and driving to work, work taxis (yellow, chequered band, roof sign),
wheels turning and front ones steering, body pitching ±0.03 rad as it accelerates/brakes, four doors swinging open
(width limited by neighbours in a row of bays) while someone gets in/out, riders sitting in it, three ages
(old/used/new paint fading), 10 paints, contact blob (`cars.ts:1-22,44-60`, `shared/cars.ts:19,80-200`).
- Position from snapshot car rows interpolated **along the way it went** between two snapshots (`carWay.ts`), a little
  extrapolation while driving bounded to a tick's distance at normal speed (`cars.ts:310-369`); taxis appear when their
  row first comes (`:329-337`).
- Ground: y and pitch from ground height under both axles, cached per update stamp (`vehicles.ts:162-191`, commit a4a47747b).
- **Draw policy** (`cars.ts:9-16,406-421,565-587`): parked & doors shut → one instanced draw **per body × age** for all
  paints: body painted white (`TINT_PAINT`), per copy `INSTANCE_COLOR` = paint at age (10–11 draws from the town view
  where 18–32 were, commit c1f04364a); taxis one draw; driving or door ajar → own entity: body whole (1 draw) while doors
  shut, apart (body + 4 door entities) while one is open (was 5 draws each, commit a38bb951c); all wheels one instanced
  draw (4 per car: scale wide×r×r, yaw+steer, spin) and all contact blobs one draw (`vehicles.ts:215-272`).
- Visibility: shown flag, not hidden on lot with basement in view (`hideOn`), inside streamed chunks, ≤ 650 m from
  camera target (`vehicles.ts:19-20,205-213`); far cars handed to the town view as tiny instanced shapes (`forEachFar`).
- Shadows: parked draws `castKeyed`; driving cars and wheels are *movers* (drawn over the cached still picture), a car
  parking/leaving inside the sun square sets `stillMoved` (`cars.ts:139-143,249-254,423-430`, commit 823ab6247: ~480
  fewer draws per redraw). Out of the house's lamps (`excludeFromLights`).
- Updates: writes only cars that moved (`stirred`) unless one came/went (`around`) (`cars.ts:459-475`).
- Dev: `?tune=cars.every/age` show every body/age (`cars.ts:55-60`).
**Hard on wgpu:** door hierarchy (entity transforms) → per-part instance matrices computed on CPU; fine. Generated car
meshes (`paintCar`, `Geo`) must be ported or kept TS → feed mesh data to Rust.

## 10. Parked bikes/e-scooters off the viewed lot — `pc/parkedRides.ts`, `shared/parked.ts`

Player: bikes/scooters stand in other gardens and where riders left them at a place they visit; vanish while ridden.
- One instanced draw per mesh per model×paint; **near model ≤ 45 m, far version (`.far.glb`) to 320 m, none beyond**,
  plus chunks and basement-lot rect (`parkedRides.ts:8-10,24-27,167-202`); `castKeyed` (`:211-214`); ground height
  re-applied when land changes (`:121-127`). Viewed lot's own bikes are lot objects (§5).

## 11. Garden birds — `shared/birds.ts` (1.8k lines, shared), `pc/birds.ts`

Player: blue tits, chaffinches, warblers, blackbirds, collared doves living in trees/bushes/hedges/roof ridge round the
viewed lot; perch with fidgets, hop, fly (bounding/direct/steady flight curves clear of houses), forage on the lawn,
flee residents/camera, come to seed thrown from a bench, roost at dusk, sing (sound reads them), reduce-motion variant
(`shared/birds.ts:5-40`).
- Model per species with 5 parts as `BuildOptions.parts` (body, head, tail, wing.L, wing.R, `:62`); one instanced draw per
  species × part mesh (≤ 25 draws), no shadows, receive shadows, not culled (`pc/birds.ts:107-118`).
- A bird is written only when its pose changed more than a hair, only changed parts (wings only in flight), only those
  buffers uploaded; Medium 08:00 ≈ 12 of 24 birds, 14 of 25 buffers a frame; CPU 0.03/0.05/0.06 ms Low/Med/High (M3 Pro),
  4× throttle 0.11/0.24/0.25 ms (`quality.ts:164-174`). Count/range 6/18 m, 24/35, 40/50 Low/Med/High (`quality.ts:250-252`).
- Perches sway with wind (`windSway`); roof ridge found from the viewed roof's vertices (CPU readback, `pc/birds.ts:238-252`,
  house roof meshes kept as `MeshUse 'read'`). Hidden over basement and in the town overview.
- Debug hooks `__birds`, `__birdFly`, `__birdTime` (`pc/birds.ts:154-156`).

## 12. House (viewed lot + neighbours) — `shared/house.ts` (4k lines, shared), `pc/house.ts`, `shared/walls.ts`, `shared/doors.ts`, `pc/wallHole.ts`

(The cutaway shader, lit windows and street belong to other inventories; listed here as far as these files go.)
Player: walls with siding/brick outside and wallpaper inside tinted per room, posts (mitred on diagonals), plinth, trims,
baseboards, windows with frames/shutters/glazing bars, door casings, per-room floors, fake contact shadows along walls,
gable/hip/flat roofs incl. L/U/ring shapes, eaves, gutters, chimneys, porches, garages; half walls; per-face coverings
from Build mode; door/window styles; diagonal walls splitting tiles; neighbours as dressed boxes with curtains glowing
at night; far versions for the town view (`farHouse`, `farLook`) (`shared/house.ts:1-31,832-2530`).
- Generated in a few ms per structure, **merged into one mesh per material ≈ 15 draws per house** (`house.ts:27-28`).
- Every wall vertex carries cutaway data (u8×4 attribute, `WALL_CUT_SEMANTIC`, `pc/meshes.ts:19-35`); the vertex shader
  lowers walls between camera and rooms: no CPU cost. Roofs/gables drawn only with walls up.
- Ceiling lid that keeps sun out of rooms is shadow-only (`pc/house.ts:9-11`, `HousePart.shadowOnly`).
- Glass: viewed house clear glass alpha-blended, drawn after other blended (`drawAfter`, drawBucket 127−10,
  `pc/meshes.ts:95-102`); per-room glass material whose emissive = warm sheen × room's glow level (rooms asleep go dark)
  (`pc/house.ts:93-143`); neighbour glass lit/dark variant.
- Door leaves that swing/slide: own pivot entity turned by renderer; timing in `shared/doors.ts` (0.45 s swing, lead =
  max(0.75 m, 1.5 m/s × rate × 0.45 s), close when nobody within 1.1 m) (`doors.ts:7-37`).
- Build-mode previews: paint/floor covering ghosts (`pc/house.ts:73-91`); wall hole hides the built wall segment under a
  wall/door/window preview via cutaway uniforms `hole`/`holeSpan` (`pc/wallHole.ts:1-52`).
- `WALL_HEIGHT` 2.8 m, `WALL_HALF` 0.07 m (`shared/walls.ts`).
**Hard on wgpu:** none special; vertex-coloured static meshes + cutaway attribute → our uber surface shader.

## 13. Template caches — `shared/templateCache.ts`, `pc/templateCache.ts`

Built templates by key (objects, garden, street, overview, items, props, birds); a template built without its file is
set aside on arrival (`invalidate`), still drawn until the owner's next build, then `disposeStale`; in-flight builds
noted and `retell`; `dropFailed` at session end (`templateCache.ts:1-15`). Bench counts template builds.
**Keep** the invalidate/disposeStale ordering: swapping a template mid-build must not leave instances pointing at freed
meshes.

## 14. Frame policies in these files

- **Held frames** (`pc/heldFrames.ts`): menus' town and paused game draw once and present nothing new until a sample of
  64 numbers changes (camera matrix, fov, clips, clear colour, layers, canvas size, fog, sun rotation/colour, draw counts
  per layer) or an asset/model file arrives / page visible again; `SETTLE` 3 extra frames, `settleMs`, `motionMs` for
  water (30 Hz); `draw(true)` forces. WebGPU canvas keeps its last texture so a held frame costs no CPU/GPU
  (`heldFrames.ts:1-24,85-157`). **New renderer:** same, by not calling `getCurrentTexture` (OffscreenCanvas in a worker
  keeps the last frame); make the dirty test explicit (renderer knows its own changes) rather than sampled.
- **Parallel pipeline warm-up** (`pc/parallelPipelines.ts`): intercepts PlayCanvas's pipeline cache so the warm-up frame's
  ~160 pipelines are made with `createRenderPipelineAsync` together: cold 69.6 s → 9.9 s (M3 Pro, Chrome 156, Metal,
  2026-11-24, commit ffd6bc49d) (`:1-14`). **New renderer:** few uber pipelines, all created with
  `createRenderPipelineAsync` up front; keep a warm-up that draws every pipeline × pass once (incl. shadow, lamp spot
  shadows, mirrors).
- Pacing: object template builds yield a frame between templates (`hooks.pace`).
- No per-frame allocations: instancing, residents, birds, objectMotion, cars all reuse scratch (`characters.ts:21`,
  `birds.ts` header).
- `MeshBuffers` (`pc/meshBuffers.ts`): growing pos/RGBA8/u32 buffers reused for build-mode overlays (town ghosts) — keep
  idea: CPU staging reused, upload `nv/ni` only.

## 15. Draw counts (measured, for budget)

- Village orbit by night, Medium WebGPU: 515 draws, 4.00 ms GPU, 3.64 ms CPU (M3 Pro; commit c088ccddc).
- Whole town at 783 m, High WebGPU: 2,450 → ~1,050 draws (small street props hidden, contact shading off, shadow
  redraw policy) (commit 823ab6247).
- House ≈ 15 draws; object lot = Σ template meshes (+ glows when lit); residents = Σ (body,part) worn × passes; birds ≤ 25;
  cars: ~10–11 parked draws + wheels + blobs + driving cars; Low merged object shadows 8–9 draws on a big lot; residents'
  shadows ≈ 38 shadow draws in the village orbit.

## 16. WebGL2-only branches (drop)

- `pc/poseTexture.ts:8-15,71-83` `texSubImage2D` path, texture-unit cache juggling, `UNPACK_ROW_LENGTH`.
- `pc/parallelPipelines.ts:12-13,34-37` no-op on WebGL2.
- `pc/heldFrames.ts:4-5` WebGL2 drawing-buffer note.
- `pc/internals.ts:69` WebGL driver info branch; `webgpuParts` returns null on WebGL2 (`:87-94`).
- `pc/characterMaterial.ts:248,305-346` and `shaders/character.ts` GLSL chunk variants (WGSL only stays).
- `pc/meshes.ts:22-25` cutaway u8 → float conversion note (both backends).
- Instancing through vertex attributes ATTR11–15 (`pc/instancing.ts:10-13,39-40`) is PlayCanvas/WebGL heritage →
  storage buffers.
- Quality `webglMsaaSamples` (`quality.ts:250-252`).

## 17. PlayCanvas internals poked (vanish with PlayCanvas; list what they did)

`_updateAabbFunc`/`_aabbVer` (instanced world box caching), `entity._app` (side apps), `wgpu.queue.writeTexture` on
`impl.gpuTexture` (pose rows), `buffer.storage`/`adjustVramSizeTracking`/`restoreContext` (`gpuOnly`), pipeline cache
`create` + `GPURenderPassEncoder.prototype` patching (parallel pipelines), directional/local shadow renderer `cull`
(`pc/internals.ts:10-31`), `drawBucket` (blend order) — pinned by `check:chunks` / `tools/render/chunks.json`.

## 18. What is hard to rebuild on raw wgpu (summary)

1. **Material system parity**: PlayCanvas `StandardMaterial` + game chunk patches (look, lamps, fog, cutaway, wind,
   atlas tile, glow tint, residents) → our own WGSL uber shader(s) giving the same pixels; residents' 9 surfaces.
2. **glTF + meshopt + quantisation + KTX2/Basis** decode in Rust/wasm, worker-friendly, with the 3-at-once/LRU-96/retry
   policy and arrival callbacks.
3. **No multi-draw-indirect in WebGPU core**: GPU-driven still means one indirect call per mesh-pipeline pair; merge
   meshes in a mega-buffer and merge materials (finish index per vertex/instance, texture arrays) to cut pairs.
4. **CPU geometry readback consumers** (table tuck, held parts re-baked, merged shadows, birds' ridge, dev tools,
   contact shapes): keep decoded geometry in Rust memory or regenerate.
5. **Shadow-map caching** (still-caster picture + movers; castKey; "moved in the sun square" tests) is renderer policy,
   not PlayCanvas — must be re-implemented exactly or perf regresses (hundreds of draws per redraw).
6. **Blend ordering**: glass after contact shadows (`drawAfter`), additive glows with −4 constant depth bias, ring/blob
   slope bias; sort back-to-front for blended.
7. **Ports of large engine-neutral TS** (residents 11k lines, house 4k, birds 1.8k, objectMotion 0.7k, cars 1k,
   modelParts 1k) — not GPU-hard, but must stay bit-exact (fixtures, recorded residents runs).

---

### Notes found while mapping
- Stale comments: `pc/poseTexture.ts:6` says "96 rows" and `characterMaterial.ts:54` "0..95"; real rows = `MAX_CHARACTERS` 1024.
- Every pass that draws residents re-skins every vertex from the pose texture (main, shadow, lamp shadows, mirrors):
  a compute skinning pre-pass is the biggest new win in this area.
