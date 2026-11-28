# Inventory: materials and shading

Scope: `web/src/render/pc/materials.ts`, `pc/characterMaterial.ts`, `pc/shaderKeys.ts`, `pc/samplerCheck.ts`, all of `pc/shaders/*`, `render/look.ts`, `render/tune.ts`. Paths below are relative to `web/src/render/`. Line numbers are from `feat/render-rs` at v0.9.0.

Short names used: **PS** = fragment shader, **VS** = vertex shader, **SP** = shadow pass, **FP** = forward pass, "engine" = the PlayCanvas 2.23 standard-material chunk being patched. Every shader file has GLSL and WGSL copies side by side. The GLSL copy is WebGL2-only and goes away. Only the WGSL logic has to be carried over.

---

## 0. Architecture today (what has to be replaced)

- **Chunk-override system** (`pc/shaders/chunks.ts`). Each "feature" is a `ShaderFeature {name, priority, glsl, wgsl}` with code for these slots: `vsDecl, vsLocal, vsNormal{when,code}, vsEnd, psDecl, psStart, albedo, opacity, metalness, gloss, reflDir, emissive, combine, end` (chunks.ts:88-113). The features are sorted by priority and joined into one set of overrides per device (chunks.ts:143, 230-305). Each feature is switched on per material with `#define GAME_*`. The result is a single "uber-shader" text whose permutations come from defines. Materials with the same defines share a program.
  - Registered features and their priorities: common 0, cutout 150, vertexTweaks 200, roomLights 205, pattern 210, cutaway 210, underground 212, plainFinish 220, resident 230, nature wind 230 (`pc/nature.ts`, outside this scope), grass 235, townBuilding 236, fieldGround 236.5, townGround 237, water 238, veilSink 239, blanket 240, impostor (`pc/impostors.ts`), softLook 300, diagView 1000.
  - Wraps work by renaming the engine function and calling it first: `getAlbedo → getAlbedoEngine(); <features>` (chunks.ts:155-186, 268-272). The same is done for `getLocalPosition` (chunks.ts:261-266), `combineColor` (275), `endPS` (277-279), `normalVS` (281-284), `uv0VS` (286), `fogPS` (288), `reflectionEnvPS/HQPS` (290), `fresnelSchlickPS` (292), `normalMapPS` (294), `reflectionSheenPS/CCPS` (296), `falloffInvSquaredPS`, `spotPS` (299-303).
  - Anchors are exact strings, replaced exactly once or the build throws (`replaceOnce`, chunks.ts:224-228). They are checked by `tools/render/chunks.json`. **All of this disappears**: on wgpu we own the whole shader.
  - **Engine-wide patches** (`patchEngineChunks`, chunks.ts:486-521) run once per device:
    - `litForwardBackendPS`: splits ambient from direct light and adds the hemi fill, room light and contact shading (chunks.ts:404-435).
    - `lightFunctionLightPS`: sun × underground × room sky share, the cloud shadow, and the forward-lamp room skip (436-446, 500-507).
    - `clusteredLightPS`: per-lamp room skip, an early-out for meshes kept out of the lamps, and the lamp shadow cone (509-519).
- **Coordinate quirk**: PlayCanvas world space is game space mirrored in z by the world root. Every PS mask read uses `gamePos(p) = (p.x, p.y, -p.z)` (chunks.ts:128-141). Fronts are clockwise because of the mirror (`GAME_FRONT_FACE`, materials.ts:74). A new renderer should drop the mirror and work in game space directly. That removes `gamePos` and every `-z` flip, including the cloud UV, the skyDir negation at materials.ts:787, and the impostor/grass engine-space notes.
- **State delivery**: about 22 global uniforms are pushed every frame in `prerender` from CPU-side `Float32Array`s, with no allocations and no change tracking ("cheaper than tracking changes", materials.ts:416-446). Two textures are global as well: `game_lotMasks` and `game_roomLight`. Materials are only re-`update()`d when something of their own changes. → On wgpu this is **one per-frame uniform block** (bind group 0) plus two textures.
- **Material kinds** (materials.ts):
  - `surface(key, opts)` (469): textured PBR. Options: vertexColors, doubleSided, planarUV, cutaway, variant, pattern (333-346).
  - `finish(key)` (480): a vertex-coloured finish.
  - `plainFinish()` (507): one shared material for every untextured opaque finish, `GAME_PLAIN_FINISH`.
  - `roadPaint()` (525): the plain finish plus depth bias −2 and slope bias −2.
  - `instanceColored(m, white)` (546): a clone with `GAME_INSTANCE_COLOR` (and optionally `GAME_TINT_WHITE`).
  - `veilSinking(m)` (570): a clone with `GAME_VEIL_SINK`.
  - `contactShadow(cutaway)` (608): unlit black decals using vertex alpha, normal blend, no depth write, slope bias −2, optionally the cutaway.
  - `adopt(m)` (599): glTF materials join the look.
  - `digInto(mi, whole)` (714).
  - Character and blanket materials (`characterMaterial.ts`).
  - Ghost, arrow and buildFx are raw shaders (§20-21).

---

## 1. Base PBR surface (`MaterialLibrary.create`, materials.ts:832-907)

- **Player sees**: every lot surface (walls, floors, roads, terrain) and every model finish. Metalness workflow, tiled in metres.
- **Inputs**: manifest `MaterialEntry`:
  - `color` (sRGB), `texture` (albedo), `normal`, `arm` (packed AO=R, roughness=G, metal=B, materials.ts:857-866), `uvScale`, `roughness`, `metallic`, `alpha`, `cutout`, `normalStrength`, `sheenColor/sheenRoughness`, `clearcoat/clearcoatRoughness`, `projection:'xz'`.
  - Tiling is from the origin: `uv·scale` with offset `1-scale` to undo PlayCanvas's top-down tiling (materials.ts:845-848). → In the new renderer just `uv*scale`.
  - The scalars multiply the packed channels (877-879). Gloss is inverted, so the value is roughness.
- **Textures**: KTX2 copy preferred, then the file (materials.ts:1027-1056). **Always loaded as UNORM, colour maps too.** Colour is decoded in the shader as `pow(c,2.2)` and mipmaps are averaged in gamma space, because the look was tuned that way. Measured: a hardware sRGB format is "3–10 % brighter on the game's textured surfaces" (materials.ts:1021-1025). → **Do NOT use `*-srgb` formats for albedo.** Use `rgba8unorm`/BCn-unorm plus `pow 2.2`, or the look shifts.
  - Anisotropy is set per preset: Low 4, Medium/High 8 (quality.ts:250-252).
  - 1×1 stand-ins of the same kind keep the shader stable while a texture loads (white, flat normal 128,128,255, ARM 255,255,0) (materials.ts:989-1004). Waiting users get the real texture swapped in (954-971).
- **Alpha < 1**: normal blend, `opacityFadesSpecular=false` so glass keeps strong reflections (materials.ts:881-886).
- **doubleSided**: cull none plus two-sided lighting (887-890). Cutout cards are cull none *without* two-sided lighting: the leaf normals are the crown's (867-870).
- **vertexColors**: vertex colour is sRGB and gets linearised (`vertexColorGamma`, plus `GAME_SRGB_COLORS` for the instance colour) (891-896).
- **Emissive**: `setEmissive` only re-uploads on a visible change: ≥2 % relative or 0.004 absolute, and on/off always counts (materials.ts:325-328, 641-652, 1058-1063). Glow levels change by time of day in tiny steps. → Write it into the per-instance/material storage buffer, also only on change.
- **Env lighting**: the `.pcenv` from the sky HDRI gives SH ambient (`ambientSH`) plus a reflection atlas (`envAtlas`). `setEnvironmentIntensity` drives `skyboxIntensity` by time of day (materials.ts:796-826). `loadEnvironment` times out after 15 s and resolves anyway.
- **Light mask**: `SUN_LIGHT_BIT=8`. `excludeFromLights` drops the dynamic bit from the landscape and street meshes so the lamps skip them (materials.ts:66-67, 732-735). See §5's early-out.
- **Hard on wgpu**: we must re-implement PlayCanvas's standard lit pipeline ourselves: GGX specular with Blinn for game materials (character.ts:409), Lambert without 1/π, SH ambient, env-atlas prefiltered reflections (HQ and LQ), sheen and clearcoat lobes, AO map, alpha test and alpha-to-coverage. The units must match exactly: `SUN_UNITS=1/π` and `SPECULAR_UNITS=2.8` (pc/lightUnits.ts:26,56). Without that the tuned look breaks.

## 2. Instance normal fix (`INSTANCE_NORMAL`, chunks.ts:307-320)

- Instanced meshes with non-uniform scale (a quilt fitted to its bed, resized objects) get `normalize(M·(n/(|M0|²,|M1|²,|M2|²)))`. That is the inverse transpose for scale × rotation without a matrix inverse. All-zero matrices (collapsed copies) are guarded by `max(...,1e-20)`.
- Applies under `GAME_LOOK && INSTANCING`. Tangents keep the plain matrix.
- → In WGSL, do the same in the VS from the instance's storage-buffer matrix.

## 3. UV generators (`uv0VS`, chunks.ts:322-401)

- `GAME_PLANAR_UV`: uv = local xz in metres (roads, flat meshes with 0..1 UVs, or the manifest's `projection:'xz'`).
- `GAME_ATLAS_TILE`: per-instance `game_atlasTile` (u, v, w, h) at ATTR8 maps the mesh uv into an atlas tile. Used for contact-shadow quads (`lotContents.ts`).
- `GAME_IMPOSTOR` (instanced): the tree card picks its column out of `IMPOSTOR_COLUMNS=8` by the eye's azimuth in the instance frame. `atan2(dot(F,Az),dot(F,Ax))`, at the lower of `IMPOSTOR_ROWS=2` heights. The eye is `game_eye`. The height comes from `game_impostor.y × |instance_line2|` (chunks.ts:348-357; impostorLayout.ts:1-3). The blend with the neighbouring side and height happens in the PS (`impostors.ts`, other inventory).
- NINESLICED: engine UI path, not used by the game, so drop it.

## 4. Soft look + light split (`softLook.ts`, `chunks.ts` backend patch) — THE game's look

- **Player sees**: a stylised, painterly shading.
  - Direct light (sun, lamps and hemi fill, with shadows) is recoloured as a wide soft ramp in the light's own colour.
  - Ambient and reflections stay at a fraction, so shadows are cool and readable.
  - A soft rim, plus 1.15 saturation.
  - Metals are shaded in their base colour.
- **Settings**: "Shading: Soft/Classic". The switch is live: `setShading` toggles `GAME_SOFT` on every lit material, and they recompile (materials.ts:738-746). `?look=soft|classic|pbr` overrides in dev (softLook.ts:326-343). → On wgpu: a uniform branch or a pipeline override constant. No recompile hitch is needed.
- **Light split** (engine patch, chunks.ts:410-435):
  - `gameAmbient = dDiffuseLight` (SH ambient, occluded).
  - `dDiffuseLight = gameHemi(n)` = `mix(ground, sky, dot(n,hemiDir)*0.5+0.5)`. A Babylon-style hemispheric light, greyed and scaled underground (softLook.ts:154-161).
  - Then, if not `GAME_OUTDOORS`, the room light (§5b).
  - Then `LIT_SSAO` contact shading: `gameContact` is read from `ssaoTexture` at the fragment's pixel, and the fill is divided by `mix(1,c,CONTACT_DIRECT)`.
- **combine** (softLook.ts:163-235):
  1. `RESIDENT_LIGHT` (§14) runs first.
  2. The AO map occludes the *direct* light too: `dDiffuseLight *= ao/contact`. PlayCanvas only occludes ambient.
  3. `dDiffuseLight *= mix(1, contact, CONTACT_DIRECT=0.35)` (softLook.ts:63, tunable). Lamps cast no shadow, so contact shading gives lamplit rooms some grounding.
  4. Contact shading is **un-applied** to specular and reflections: `1/max(contact,0.05)`. Otherwise taps and towel rails go black (177-189).
  5. `dSpecularLight *= SPECULAR_UNITS (2.8)`. Finish layers get the same for sheen and clearcoat specular (75-92).
  6. `gameAlbedo = albedo*0.96` (the DIELECTRIC F0 is taken off; 39).
  7. Underground grey and scale go on the ambient and reflections (199-205).
  8. A room reflection is scaled by `(direct+ambient)*ROOM.wall(0.7)` (206-209). Finish layers do the same (99-129).
  9. `pbr = combineColorEngine(...)`.
  10. **SOFT ramp** (213-229):
      - `base = albedo * mix(0.96, 1, metalness)` (BASE, 42-55).
      - `ambient = max(pbr - direct, 0)`.
      - `light = direct / max(lum(base), 0.06)`, `lightAmt = lum(light)`, `lightCol = light / lightAmt`.
      - `lit = smoothstep(0, 1.3, lightAmt)`.
      - `shade = mix((0.72, 0.8, 1.15), (2.3, 2.15, 1.85), lit)`.
      - `soft = ambient*0.6 + base*shade*lightCol*clamp(lightAmt*0.42, 0, 1)`.
      - Rim: `*(1 + 0.35*(1 - n·v)^3)`.
      - Saturation: `mix(lum, soft, gameSaturation)`, where the default 1.15 is overridable per surface (skin 0.88).
      - `max(0)`.
  - It runs before emission, fog and tone mapping.
- **Cost**: ALU only, roughly 40 flops per fragment. No textures except the SSAO read.
- **Hard on wgpu**: nothing conceptually. Everything depends on getting the *intermediate* PBR terms identical to PlayCanvas's (`dDiffuseLight`, `dSpecularLight`, `dReflection`, `litArgs_ao`, `combineColorEngine` incl. sheen/clearcoat layering). Golden-image tests against the PC build are a must.

## 5. Room lights (`roomLights.ts`) — lamps light only their own room

- **Player sees**:
  - A lamp never lights the room behind a wall, even though lamps cast no shadows (by default).
  - The outside faces of walls are not lit by indoor lamps.
  - Window reveals and door edges take the room's light, not the garden's blue.
- **Data**: `game_lotMasks`, one RGBA8 texture, 256 wide × (1024+256) rows, nearest, no mips (materials.ts:221-286):
  - Rows 0..1023: room ids per tile, up to 4 storeys × 256. R,G = room (16-bit). B,A = the half-1 room of a diagonal-split tile. A bit 7 = split, bit 6 = 'dn' diagonal.
  - Rows from `WINDOWLESS_ROW=1024`: the windowless mask (§7).
  - Uniforms: `game_roomLightArea` (x0, z0, w, d) and `game_roomLightBand` (lowest storey, count, storey height, enabled).
  - CPU repacks and re-uploads the whole texture only when the mask actually changes (deep compare, materials.ts:288-322).
- **Algorithm**:
  - `gameRoomOf(p)` (roomLights.ts:99-118): find the storey from p.y, the tile, `texelFetch`, and the diagonal half test. 0 = unknown (every lamp lights), 1 = outdoors, ≥2 = room.
  - The fragment's room is read once (`gameRoomHere`, a lazily cached private) at `pos + n*0.1` (`OUT`), so a wall's two faces belong to the rooms they face.
  - Per lamp: `gameRoomSkip` reads the lamp's room and skips the lamp if both rooms are known and differ (140-145).
  - It is patched in after `decodeClusterLightCore` in the clustered loop, and after `lightColor` for forward lights (`?lights=forward`) (217-227).
  - `gameRoomLitAt` (125-139): if a fragment is outdoors by the mask but within `WALL_HALF` of a tile edge with a room beyond, it takes that room's light. Up to 2 more fetches. The lamps themselves keep the strict mask: letting them through made orange specks at corner seams (commit 265c198e9).
  - **Early-out**: meshes without the dynamic-light bit return at the start of `addClusteredLights`, before reading clusters at all (`noLamps`, 229-233; chunks.ts:515).
- **5b. Per-room light** (`game_roomLight`, a 256×1 RGBA8 texture, nearest; materials.ts:198-246):
  - Per room id: R = lamp bounce level, A = sky share.
  - In the backend patch (chunks.ts:422-429): `gameAmbient *= sky*roomDayAmbient`, `fill = fill*(sky*roomDayFill) + roomBounce*R`.
  - The sun is multiplied by `gameRoomSky` (chunks.ts:442-446).
  - Rule (commit 51b4d1610): a lamplit room keeps 15 % of the sky and moon light, and its bounce is 8 % of a lamp's brightness, from every side.
  - Uniforms: `game_roomBounce`, `game_roomDayAmbient`, `game_roomDayFill` (`setRoomBounce`/`setRoomDay`, materials.ts:767-783).
  - `setLight` uploads only when a byte changed (227-246).
- **Lamp falloff** (`falloffInvSquaredPS`/`spotPS` overrides, roomLights.ts:234-255):
  - Distance: physical `1/d²` with PlayCanvas's range window (`getFalloffWindow`). Lamp ranges are set past their reach for it.
  - Spot: if inner cos < −0.5 the lamp is all-round (`ALL_ROUND_COS`; an unshaded lamp drawn as a spot only to get one shadow map).
  - If inner == outer: spherical-Gaussian cone `exp2(6.6439/(1−cosOuter)·(cos−1))`, which gives 1/100 of the light at the edge (`CONE_EDGE`).
  - Otherwise the glTF cone, squared.
  - The engine's own is used for non-game materials.
- **Lamp shadow cone** (roomLights.ts:207-215): `mix(1, shadow, smoothstep(coneEdge, fadeStart, dot(L, spotDir)))`. Past the map's 156° cone the lamp shines unshadowed. Uniform `game_lampShadowCone`. This applies to every material, not only game ones.
- **Cost**: 1 texelFetch per fragment (cached), plus 1 per lamp evaluated, plus up to 2 for wall edges, plus 1 for room light. Integer math on bytes via `floor(v*255+0.5)`.
- **Quality**:
  - Low: no clustered lighting, the 4 nearest lamps as forward lights, glTF falloff, no lamp shadows.
  - Medium: clustered (≤32 lamps), 2 lamp shadows.
  - High: clustered, 4 lamp shadows (quality.ts:56-66, 250-252).
  - Measured lamp shadows (c088ccddc, M3 Pro, Medium WebGPU, village by night): none 4.00 ms GPU / 515 draws, 2 lamps 4.26 ms / 526, 4 lamps 4.72 ms / 530. The point-light spike had cost 6.46 ms and 1,216 draws.
- **wgpu**:
  - Our own clustered or tiled light list (compute-built) replaces PlayCanvas's clustered atlas.
  - Put the room id per light in the light record (computed once on the CPU), so the per-lamp fetch is gone. Cheaper than today.
  - The mask becomes an `r32uint`/`rgba8uint` texture, or a storage buffer read with integer ops. No float packing.
  - Lamp shadows need a spot shadow atlas with PCF3/PCF5 (`clusteredSpotShadows` anchor, chunks.ts:198) and the cone fade.

## 6. Cutaway + dig (`cutaway.ts`)

- **Player sees**: walls drop to stubs or vanish depending on wall mode and camera direction. Build mode's preview hole hides a stretch of wall. The landscape is dug away over a basement in view.
- **GAME_WALLCUT VS** (cutaway.ts:39-49):
  - Per-vertex `game_wallCut` vec4 at ATTR7: maskA, kind, maskB, sink (mm).
  - The 4 look-bits are decoded with `floor(fract(x/(2,4,8,16))*2)` dotted with the `game_wallCutLook` vec4 (1 where the camera looks along ±x, ±z). The vertex is cut when both masks hit, or when all walls are down (`params.x`).
  - kind 1: `y = min(y, stubHeight - sink*0.001)`.
  - kind 2: collapse to the point (0, −2, 0), giving degenerate triangles, so nothing is drawn. That covers windows, panes, wall above or beside openings, and door leaves. Lowering below the floor was wrong for upper storeys.
  - Not applied in the SP: the house casts at full height.
  - Zero CPU cost.
  - Every mesh using the material must carry the attribute (WebGPU fails otherwise).
- **Hole** (PS, 60-69): discard within `holeSpan.x` of the segment `game_wallHole` (x0, z0, x1, z1) between heights y and z.
- **GAME_DIG** (PS, 70-75):
  - Discard landscape fragments inside `game_digRect` above `digSpan.y` while on.
  - `game_digMesh` is a *mesh-instance* parameter over the material's 0, because landscape finishes are shared with models. 1 = dig above y, 2 = dig at any height (water, so the sea sheet doesn't flood the pit) (materials.ts:714-726).
- **Uniforms**: `game_wallCutLook`, `game_wallCutParams` (all down, stub height), `game_wallHole`, `game_wallHoleSpan`, `game_digRect`, `game_digSpan` (materials.ts:428-440).
- **wgpu**:
  - Integer bit masks (`u32`) instead of fract decoding.
  - `game_digMesh` becomes a per-instance flag in the instance buffer.
  - Discard kills early-Z on those pipelines. Keep DIG and the hole off the main opaque pipeline unless active: separate pipeline variants, or a per-draw flag.
  - Collapse-to-point stays: degenerate triangles cost VS work but no raster.

## 7. Underground + windowless rooms (`underground.ts`)

- **Player sees**: a basement in view, and windowless rooms on the storey in view, are lit by lamps only, day and night. In the basement the fill and ambient keep their brightness but are greyed (no blue moonlight).
- **Algorithm**: `gameUnderground(p)` once per fragment in `psStart` (underground.ts:38-64).
  - Inside `game_undergroundRect` while `lit.w`: `under = lit.xyz`, `gameGrey = true`.
  - Inside `game_windowlessBand` heights and `game_windowlessArea`: fetch the byte at row `WINDOWLESS_ROW` of `game_lotMasks`, with bits tile=1, half0=2, half1=4, dn=8 (diagonal halves).
  - `gameUnder.x` scales the sun (chunks.ts:437-441), `.y` the hemi fill (softLook.ts:156-159), `.z` the ambient and reflections (softLook.ts:199-205).
  - Skipped under `GAME_OUTDOORS` (the ground) and in the SP.
- **Data**: `DigState` (materials.ts:113-171). `lit` defaults to (0, 0.1, 0.1). `darken()` uploads into the shared mask only on change. It shares a texture unit with the room mask because of the WebGL2 16-unit limit, which is no longer needed.
- **Cost**: a few compares plus ≤1 fetch.

## 8. Cloud shadows (`clouds.ts`, patched in chunks.ts:500-507)

- **Player sees**: drifting cloud shadows dim the sun on the land.
- **Algorithm**: in the directional light's colour, `lightColor *= 1 - cloud.w * texLod0(cloudMap, posW.xz*cloud.z + cloud.xy).r` (clouds.ts:23-28).
  - `game_cloud` = (offset xy, 1/span, strength, 0 at night). Made and drifted by `pc/cloudShadows.ts`.
  - GAME_LOOK only.
- **Quality**: `cloudShadows` is false on Low and true on Medium/High (quality.ts:203-207, 250-252).
  - It is compiled out entirely when off: the patch is omitted (chunks.ts:505).
  - `?diag=noclouds` measures it.
- **wgpu**: one sample in the sun term. Note: today it uses `vPositionW.xz` (PlayCanvas space, z mirrored).

## 9. Env BRDF / Fresnel (`envBrdf.ts`)

- **Lights**: the full Schlick term `F0 + (1−F0)(1−v·h)^5` whatever the roughness. PlayCanvas's version never rises for gloss < 1 (envBrdf.ts:52-65).
  - Measured: without it the golden-hour menu shot was about 10 % dark, with faint sun shadows on the lawn.
- **Sky reflection** (67-111): Lagarde's roughness-aware term `F0 + (max(gloss,F0) − F0)(1 − n·v)^5`. Applied as the added reflection × Lagarde/Schlick, because PlayCanvas multiplies by Schlick afterwards.
  - → On wgpu, write Lagarde directly and skip the divide.
- **Room reflection**: if the fragment's room is ≥2, the reflection is replaced by a unit "room picture", `mix(ROOM.floor 0.45, 1, smoothstep(−0.5, 0.5, reflDir.y))`. `gameRoomRefl = true`, and combine later scales it by the room's light × 0.7 (§4). So fridges and bathtubs indoors don't mirror the open sky.
- **Note (WGSL)**: the sky reflection is always sampled, even when it is replaced, because there are no texture reads under a non-uniform branch (surface.ts:242-243). On wgpu use `textureSampleLevel`, which is allowed in non-uniform flow, and actually skip it indoors.

## 10. Normal-map strength (`bump.ts`)

- `normalize(n*(b, b, 1))` instead of PlayCanvas's `mix(flat, n, b)`. Measured: PlayCanvas came out about 6 % flatter at the lawn's 0.8, giving tighter noon highlights and a weaker low-sun sheen (bump.ts:1-10, 20-33).
- `bumpiness = entry.normalStrength ?? 1` (materials.ts:855).

## 11. Surface features (`surface.ts`)

- **VERTEX_TWEAKS** (44-129):
  - `GAME_INSTANCE_COLOR`: per-instance RGBA at ATTR10 multiplies the albedo. It is sRGB→linear `pow 2.2` with `GAME_SRGB_COLORS`.
  - `GAME_TINT_WHITE`: applied only where the vertex colour is pure white (min channel ≥ 0.998). Used for parked car paint.
  - `GAME_GLOW_TINT` (models.ts:1288, `glowByInstance`): the instance colour multiplies the (unlit, emissive) vertex colour. Alpha ≤1 multiplies the vertex alpha (the overview's lot highlights blend by it). Alpha >1 multiplies the emission past PlayCanvas's vertex-colour clamp, for a lamp's glass at `LAMP_GLASS=1.5`× (lightUnits.ts:66).
- **PATTERN** (131-162), procedural with no texture:
  - `GAME_PATTERN_STRIPES`: wallpaper stripes 12.5 cm apart along `(x+z)*8` in world space, depth 0.12. Faded where finer than a pixel via `fwidth` (anti-alias by fade).
  - `GAME_PATTERN_WHITEWASH`: wood limed pale, `1 − (1 − mix(albedo, luma, 0.3))*0.65`.
- **PLAIN_FINISH** (164-226): **draw-call batching trick.**
  - Metalness and roughness come from the vertex colour's alpha (`encodeFinish`: alpha ≥0.5 = metal, roughness from the rest; matte default 0.375 without vertex colours). So a model with five untextured finishes is one draw on one material.
  - Metals don't reflect the ground: a downward reflection dir is flipped up, scaled by 0.3 and normalised (`SKY_FOR_GROUND`).
- **FINISH_LAYERS** (`GAME_FINISH_LAYERS`, 228-281; materials.ts:925-946): cloth sheen (`sheenColor`, `sheenGloss` used as roughness, *not* inverted) and lacquer clearcoat (`clearcoat`, `clearcoatRoughness`, inverted).
  - Inside a room the layers reflect the room picture: sheen 1, clearcoat floor→wall mix.
  - Specular ×2.8 and room light in combine (§4).
  - **Quality**: `finishLayers` is off on Low (quality.ts:217, 250). `?diag=nolayers` measures it (materials.ts:913-918).
  - Set before the first finish, since it is a compile-time define.

## 12. Cut-out finishes (`cutout.ts`, materials.ts:654-704, 862-871)

- **Player sees**: tree leaf cards that stay full at every distance with 1-pixel crisp edges, and no screen-filling leaves when the camera is under a crown.
- **Algorithm** (cutout.ts:34-47; all passes incl. the SP):
  1. Mip level from `dFdx/dFdy(uv*texSize)`. `alpha *= 1 + 0.25*mipLevel` stops thinning far off.
  2. FP only: `alpha *= smoothstep(1.2, 2.4, distance(eye, posW))` (eye distance, not depth, so ortho catalog shots work).
  3. `alpha = clamp((alpha − 0.5)/fwidth(alpha) + 0.5)`: a sharpened 1-pixel edge.
- **AA mode**:
  - With MSAA: alpha-to-coverage plus alpha test `min(cutout, 0.125)` (`CUTOUT_COVERAGE_TEST`: under 1/8 covers none of 4 samples).
  - Without: a plain test at `entry.cutout`. Live switch via `setCutoutCoverage` (materials.ts:654-704).
  - PlayCanvas drops A2C for targets without samples (the SP, catalog pictures).
- **Policy**: never blended, so thousands of trees stay in the opaque pass. The opacity map is the albedo's alpha channel. Cull none.
- **wgpu**: `alpha_to_coverage_enabled` in the pipeline's `MultisampleState`, plus `discard` for the test. The SP needs a depth-only pipeline *with* the alpha test (a fragment stage). Derivatives must be in uniform control flow (WGSL rule; the code already respects it).

## 13. Fog / haze + land veil (`fog.ts`)

- **Player sees**: aerial haze. In the menus and town view the land fades into the sky at its edge, and woods sink into the land as they fade.
- **Haze** (fog.ts:5-31, 150-197):
  - Exp² fog with *eye distance*, not depth, so the sides are as thick as the middle.
  - Distance counted from `game_fogFrom` m (0 for the play camera, a share of the camera distance for the town/menu views, `shared/townCamera.ts`).
  - Factor `pow(f, 2.2)` (linear space, about 2.2× stronger near).
  - `fog_density` = `LOOK.fog` 0.0032 (look.ts:117). The fog colour is the time-of-day `clear` colour.
- **Land veil** (`setLandVeil`, fog.ts:268-283):
  - Uniforms `game_landVeil` (centre xz, half-extents) and `game_veilFade` (fade m, strength, near m, edge m).
  - Strength = `smoothstep(0, fade, outside-rect distance) * smoothstep(0, near, eyeDist)`, raised to whole over the last `edge` m near the landscape's cut curtain (`veilStrength`, 140-145).
  - What the veil takes goes to **the sky dome colour behind the fragment** (`gameSkyAt`), not the fog colour.
- **`gameSkyAt`** (48-110): the dome is evaluated analytically from 4 uniforms (`game_skyLow/High/Sun/Glow`, `setSky` 240-248). Bilinear between the 4 dome-grid vertices around the direction (`SKY_ROWS × SKY_COLUMNS` grid from `shared/skyMap.ts`, band smoothstep, two-power sun glow, then double `pow 2.2`). That is 4 dome evaluations, each with `pow` and a band smoothstep.
  - It was done with uniforms "because the ground's program on WebGL2 reads 16 textures already". → On wgpu a small dome LUT texture (or one precomputed per frame) is cheaper.
- **Cost policy**: the veil block runs only if `veilFade.y > 0 || veilFade.w > 0` (uniform branch). "The game nearly always" has no veil.
- **skyFog** (210-233): the landscape's cut-edge curtain (`landHaze.ts`) is pure sky colour.
- **VEIL_SINK** (`GAME_VEIL_SINK`, 304-335, VS, instanced, not in the SP):
  - Each wood tree or bush copy is scaled about its foot by `(1 − veil)²`.
  - Reason: haze takes a crown and the ground alike, so dark domes stood on a hazed field.
  - The SP is skipped because the sun map is only redrawn when something changes.
- Non-game materials (unlit decals, particles) keep PlayCanvas's own fog.

## 14. Residents (`character.ts` 1182 lines, `characterMaterial.ts`)

- **Instancing model** (characterMaterial.ts:1-24, character.ts:1-41):
  - One instanced draw per (body type × part); one copy per resident wearing it.
  - **Every per-resident datum lives in a row of `game_simPoses`** (RGBA32F, one row per resident, ≤96 rows: residents then servers; nearest, no mips; layout `shared/characters/layout.ts`):
    - bone matrices: 3 texels each = affine rows (`BONE_TEXELS`),
    - appearance texels (`APPEARANCE_TEXELS`: colours, cuts, ease, shirt, age, sway lag at `SWAY_TEXEL`),
    - morph weight pairs (`MORPH_TEXELS`, expression first, then identity).
  - Per instance: the matrix (identity; the bones carry the placement) plus `game_simRow` (float) at ATTR10.
  - Nothing per resident is in a material or define, so no compiles when residents change clothes or faces.
  - PlayCanvas skinning is not used: a skinned mesh can't be instanced, and morphs steal the instancing attributes.
  - Never culled, because the bounds are bind-pose at the origin.
- **Vertex format** (characterMaterial.ts:72-94), 80 B interleaved:
  - position f32×3, normal f32×3,
  - joints u8×4, weights unorm8×4,
  - fields f32×4 (ATTR7), morph f32×4 (ATTR8; x = −1 means none), tone f32×4 (ATTR9).
- **VS** (character.ts:543-657):
  - Skinning: `matrix_model·instance·Σ wᵢ·boneᵢ`. 3 texelFetch per bone, and **zero-weight bones skipped** ("most vertices have one or two"). The 4th row is the weight sum (565-582). It runs in a replaced `transformInstancingVS` (`RESIDENT_INSTANCING`, 339-368), so `vPositionW` and the normal are skinned for every later feature (rooms, basements, fog, diag).
  - `game_simShown` row filter: 64 bits packed as 4 floats × 16 bits. A row that is off collapses its copy. Used by mirrors to draw only residents seen in the glass. Rows ≥64 always draw (583-591).
  - **Face morphs** `GAME_SIM_MORPH` (606-633):
    - Morph texture `game_simMorphs` (RGBA16F, characterMaterial.ts:131-144). The per-vertex block is base, slot, count.
    - Loop over ≤`MORPH_TEXELS` pairs. The expression part early-exits on a zero weight. Each pair is a channel → lookup in the header → delta position and normal texels.
    - A first channel of −1 in the row means no morphs this frame (face too small on screen): a **CPU-side LOD**.
    - The normal delta is added via a wrapped `getLocalNormal` (`RESIDENT_NORMAL`, 523-541).
  - **Cloth ease** (`easeCode`, 206-293): painted clothes on the body are pushed out along the normal by the garment's looseness (appearance texel 8). Hang from chest to waist, seat, leg from knee to ankle, sleeve, thin near the neckline, scaled to life stage by `y/fieldsY`. Tucked tops, and skin pulled in under shells (`CUT.inside` 6 mm).
  - Seated corrective on shells: `tone.xyz × texel4.z` (634-638).
  - **Sway** (`swayCode`, 298-337): hair and hems lag by the row's lag vector × looseness (hair: baked tone.x; hems: the distance from the hem, under the hips only), never towards the body axis. Below the shoulder line the back is treated as a wall.
  - **Shadow casters** `GAME_SIM_CASTER`: a low-detail body and shells drawn in by 12 mm along the normal (not the hands) in the SP, to kill acne where the low-detail body stands outside the full one (78-84, 640-649). Shadow materials are kept out of the lit set, so a look switch never recompiles them (characterMaterial.ts:357-362).
- **PS by surface define** (character.ts:767-993; `GAME_SIM_BODY/_CLOTH/_CUT/_HAIR/_WISP/_BROW/_LASH/_EYE/_MOUTH/_FAR`):
  - **Body**: painted top, bottom and shoes coverage with AA edges. Fabric bands per cut edge with a stitch line (`BAND` widths; faded under a few pixels).
    - Skin: resident colour, blush, lid crease, lip tint (rose, `LIP_*`), age folds × age.
    - Open-jacket shirt V and apron (`SHIRT_MIX`); shade under a loose garment's edge (`EDGE_SHADE` 0.3 within 18 mm).
    - Inside of a trouser shell darkened; baked AO (tone.w, `AO_DARK` 0.8, `AO_GAIN` 1.5, deepens with age 0.6).
    - Roughness: painted cloth micro 0.15, lips 0.25.
  - **Cut shell** `GAME_SIM_CUT` (trousers; one mesh for every legged bottom): opacity 1 inside the resident's waist and leg cuts, 0 past them, with a 1-pixel edge. Alpha test 0.5 plus alpha-to-coverage, opaque (characterMaterial.ts:300-305). Lining 0.5 dark on back faces.
  - **Cloth shells**: flat colour per category, darker soles, skirt and jacket hems. Shoes: midsole, dark collar lining, laces as procedural bars evened out when small (`LACE`). Polished shoes gloss 0.55.
  - **Hair**: clumps (tone.z), depth (tone.y), enclosure (tone.w). A sheen band painted from the normal (Kajiya-Kay, light from above, `HAIR_BAND` with `fwidth` LOD), plus a real **Kajiya-Kay specular** replacing Blinn (`RESIDENT_HAIR_SPECULAR` 412-435: strand = up projected; shift by lock; gain 5, power 40). Matte micro ≤0.38.
  - **Wisps** `GAME_SIM_WISP` (130-200, 442-478): procedural strands on thin quads past the hair edges.
    - 500 cells/m, 3 layers each 0.71 sparser, with tufts, curl, breaks, lean and part.
    - Coverage = 1 − Π(1 − layer). Blends to the mean cover when `fwidth` ≥0.5–1.2 cells, and fades as the face shrinks (`WISPS_PX`).
    - `dAlpha = sqrt(cover)`, because blend × A2C both apply it. Alpha test 0.1, A2C, normal blend (keeps a transparent canvas covered), cull none (characterMaterial.ts:288-299).
    - Wisp normals are turned to the viewer when edge-on (facing ≥0.5).
    - SP: alpha 1.
    - Cost: 3 layers × ~25 ALU plus `sin`/hash per pixel. Costly but small on screen.
  - **Eye**: sclera, iris with limbal ring, pupil (fields), lid shade 0.45, ball darkening 0.3, clearcoat 1 / 0.97 (characterMaterial.ts:313-317). Catchlight emission 0.85 × clamp(lum(light on eye), 0.05, 1) (`RESIDENT_LIGHT` 500-503).
  - **Mouth**: tongue, mouth plate, teeth with gap lines evened out when small. Reflectivity 0.35, ambient 0.35.
  - **Brow / lash**: own colours; lash albedo (0.16, 0.12, 0.10); cull none.
- **Skin lighting**:
  - `RESIDENT_DIFFUSE` (375-406) replaces `lightDiffuseLambertPS` on the body: wrap lighting `(nl + 0.3)/1.3` on skin. It accumulates `gameSimWrapped`/`gameSimWrap`.
  - `RESIDENT_LIGHT` in combine: the wrapped share is tinted by `SKIN_SCATTER` (1, 0.52, 0.4) (fake SSS); specular × 0.55 × occlusion on skin; reflections × occlusion; saturation 0.88 on skin.
- **Rules**: derivatives only in uniform control flow, using `select`/`mix` (character.ts:39-40).
- **Materials**: one per surface (+ per mouth part, + morph, + far, + shadow), cached by key (characterMaterial.ts:241-370). Base roughness by kind (body 0.55, cloth 0.85, hair 0.5, eye 0.25, …; 263).
- **wgpu**:
  - Pose rows → a **storage buffer** (struct per resident), written straight from the sim's shared memory. No texture upload; this is the big win.
  - The morph texture → a storage buffer. Indices become real `u32`/`u8x4` attributes.
  - The `simShown` bitmask → a `u32` array or per-view instance culling in compute.
  - The surface variants stay as pipeline permutations (about 12).
  - Hard parts: parity of every procedural detail; wrapped-Lambert accumulation per light inside our own light loop; Kajiya-Kay replacing the specular per light.

## 15. Blankets (`blanket.ts`, characterMaterial.ts:383-426)

- One quilt mesh per body type, instanced per sleeping resident.
- Per instance: `game_blanketExt` vec2 (ATTR8: stretch past the toes towards the bed's foot within `game_blanketRange` (toeZ, footZ), plus a pull-up line) and `game_blanketTint` vec3 (ATTR9, linear).
- VS: below the pull line it folds flat onto the mattress, then a smoothstep stretch along z. **Applied in the SP too.**
- PS: the tint multiplies the albedo except on the turned-down sheet band (`v < SHEET`).
- Material:
  - 512² canvas-drawn quilting texture: diamond stitches plus a sheet band, mips, aniso 4, linear bytes decoded `pow 2.2`.
  - Sheen 0.45, roughness 0.88, cull none, two-sided lighting.
- wgpu: bake the canvas texture offline or on the CPU in Rust (no DOM canvas in the worker; OffscreenCanvas 2D does work, but Rust is simpler).

## 16. Grass blades + lawn ground (`grass.ts`)

- **Player sees**: real 3D blades near the eye that wave in gusts, lean, get pushed aside by residents, and follow mown/rough/worn lawn maps. Beyond them a ground tone carries the same gusts and colour, so there is no visible edge.
- **GAME_GRASS VS** (grass.ts:246-345). **A fully procedural vertex shader.** The mesh holds only (t, side, blade#) per vertex. Each instance is a 2 m patch (its matrix only moves it).
  - **Hash**: a PCG-like `uvec3` hash of the patch cell and blade number (`gameGrassHash`) gives root, yaw, height, width, shade and flutter phase.
  - **Distance LOD**:
    - `share = min(1, near/dist) * game_grassDensity`.
    - Blades with index/perPatch > share are culled, shrinking over the last 20 %.
    - The remaining blades widen by 1/share (≤6×) so coverage stays even.
    - Everything shrinks out towards the reach `game_grassEye.w` (from 75 %).
    - Culled blades collapse to a point under the ground.
  - **Height**:
    - Coverage from `game_grassColour.a` (land grassiness), min with the town mask `game_grassTown.r` in town.
    - Lawn map `game_grassLawn` (`shared/lawn.ts`): R tone, G dryness, B earth, A rough. Sampled with a double-smoothstep tile UV so mown stripes have edges and no bilinear lines.
    - Mown 0.085 m; rough short 0.09 / long 0.26 m chosen by low-frequency noise from the gust texture.
    - Worn earth thins blades one by one.
  - **Wind**: two octaves of `game_grassGust` drift along `game_wind.zw`, with time `game_wind.x` and strength `.y`. Per-blade flutter `sin`. Bend 0.1 + 0.62·gust.
  - **Push**: a loop over `game_grassPush[16]` (x, z, strength), strongest first, `break` on zero. Radius 0.5 m.
  - **Shape**: tip length clamped to 0.94 h, height preserved. Quadratic Bézier root→tip, width ∝ (1−t)^0.7.
  - **Normal**: the curve normal flipped to face the eye, rounded across the blade by the side, then **bent towards the sky 0.85→0.95 with distance (8–50 m)**, so a far lawn never draws dark. Passed through `vsNormal`.
  - **Colour, computed in the VS** and passed as varying `vGameGrass` (rgb, t):
    - ground colour `pow 2.2` × albedo mean, × lawn-map tone/dryness/rough tint (`mapped`), × ground shade (`game_grassTown.g`, faded at night by `game_daylight`), × grade (sat 0.88, value 0.95, red ≤ 0.8 green), desaturate 0.85,
    - root 0.72 → tip 1.02, yellow tip, ±4 % per blade, gust lightening,
    - far blend to the plain lawn colour over 45–85 % of the reach.
  - PS: `dAlbedo = vGameGrass.rgb` (cheap PS).
  - **Not in the SP** (blades cast no sun shadow).
  - VS cost: ~6 texture reads (colour, town, lawn, 3× gust incl. earth), the push loop ≤16, about 150 ALU per vertex.
- **GAME_GRASS_GROUND PS** (grass.ts:413-475), on the terrain:
  - Derivatives computed first, outside branches.
  - Coverage `textureSample` with mips (avoids far shimmer).
  - Lawn amount from vertex alpha, faded outside the town by `game_grassTownSize.zw`.
  - Branch only where lawn exists (roads and fields skip the gusts):
    - town mask, gusts (2 reads), `textureSampleGrad` lawn map with explicit gradients, earth with ragged edge (1 gust read),
    - speckle soften 0.6, mapped tone, grade,
    - darker "under blades" near the eye blending to far,
    - gust lightening, bare earth colour.
  - Then the ground shade × night factor.
  - Values were tuned from picture sheets (2026-11-11 `tools/bench/play.mjs --sheet lawn`; `bench-results/jump/ground/notes.md`): the soften cut most of the frame-to-frame shimmer.
- **GAME_PAD_MASK PS** (401-411): discard terrain inside a lot where the R8 `game_padMask` (1 byte/m over `game_padArea`) says so. The lot pad is its own slab.
  - Commit ce273817e: replaced 32 rectangles per tile with this mask to fit 16 texture units (ground: Low 14, Med 14, High 15 of 16).
- **Uniforms** (grass.ts:36-50): `game_wind`, `game_grassEye`, `game_grassDensity`, `game_grassArea`, `game_grassTownSize`, `game_grassTone`, `game_daylight`, `game_grassPush[16]`, `game_grassGroundEye`. Per-instance attribute `game_grassSlope` (patch ground slope). Tunable `LAWN` (`?tune=lawn.*`).
- **Quality**: `grass {radius, density, nearest}` is Low 45/0.5/1, Med 60/1/0, High 90/1/0; `lawnDensity` 0.5/1/1 (quality.ts:250-252).
- **wgpu**:
  - The natural next step is **compute-generated blades**: cull patches and blades into an indirect draw buffer, so blades beyond the share are never emitted. Today they are collapsed in the VS (wasted VS invocations).
  - Pushers go in a storage buffer.
  - WGSL `textureSampleLevel` works in the VS (it already uses level 0).

## 17. Water (`water.ts`)

- **Player sees**: rippled lakes and sea, rivers whose ripples run downstream, foam streaks in rapids, a held-down sun glint.
- **Algorithm** (water.ts:98-137), all reads outside branches:
  - **Flow map** `game_waterFlow` (one texel per land sample; RG = direction × speed around 128, B = foam; `shared/waterFlow.ts`) at `game_waterArea`.
  - **Still**: 2 ripple layers (sizes 5.3 m and 2.1 m, drifting two ways; the second drift is 0 under Reduce motion, `game_waterClock.y`).
  - **Running**: the classic two-phase flow map. Two reads offset by the flow × phase, half a cycle apart (cycle 1.4 s), weight `|1 − 2·phase|`. Blended by `smoothstep(0.02, 0.2, speed)`.
  - **Normal**: tilted by the slope after the normal is computed (in the `gloss` slot; engine z flipped) (148-152).
  - Tone ±16 % / 26 %.
  - **Foam**: 2 phases × 3 taps back along the flow (streaks 1.4 m), contrast restored ×1.7. Threshold from the flow's B (`foamReach` 0.5, edge 0.18, ≤0.85). It lightens, makes the water opaque (`alpha → 1` × 0.9) and rough (gloss 0.3).
  - **Sun glint**: `dSpecularLight = min(spec*0.25, 0.6)` in combine before the soft look (154-157).
  - Ripple texture `game_waterRipple` (RG slope, B height, A foam noise) is made at run time (`pc/water.ts`).
- **Cost** (header, water.ts:18-19): "Eleven reads a pixel of water: five cost less than what the frame's time wanders by on every preset and both backends (river filling the play view, M3 Pro, 2026-11-17), so Low has it too." 1 flow + 2 still + 2 run + 6 foam = 11.
- **Not in the SP.** Tunable `WATER` (`?tune=water.*`).
- Dig mesh 2 (§6) keeps it out of basements.

## 18. Town-view buildings (`townBuilding.ts`)

- **Player sees**: at town scale every far house and building is drawn with procedural windows, shopfronts and fascias, and windows glowing at night.
- **Batching trick**: 5 unit meshes (walls box; gable, hip, flat and mansard roofs), **one instanced draw each, 5 draws for the whole world** (commit 91a331490).
- Per instance: `game_townWall` (ATTR10: wall sRGB + plinth m), `game_townRoof` (ATTR8: roof sRGB + window style), `game_townInfo` (ATTR9: seed, eaves height, shop fascia #, lit share).
- VS (90-109):
  - Vertex colour R picks wall vs roof; G is a tone.
  - The instance scale is undone so windows are in face metres (6 m terrace vs 30 m flats). `tAlong` picks x or z by the normal.
  - Windows only on side walls of the walls draw (`game_townPart`); factor 0.6 on the ends.
  - Not in the SP (no vertex colour there).
- PS (147-186):
  - Storey 3 m, sill 0.95, head 2.15, bays 2.7 / 2.3 m, pane 0.4.
  - Shop ground floor: 0.35–2.45 m, pane 0.8, paler glass, 4 fascia colours by seed.
  - **AA**: `gameTownPulse` blends to the average duty `hi − lo` when `fwidth` > 0.12–0.45, so there is no far shimmer.
  - **Fade-in dither**: an interleaved-gradient-noise (`52.98·fract(dot(px, (0.0671, 0.0058)))`) discard against `game_townFade` (no blending, stays opaque).
  - Night lit windows: a hash of (building, storey, bay) < lit share, with shops half as often. Emission `game_townGlow × lit`.
- Materials: a copy of the plain finish (§11) plus `GAME_TOWN_BUILDING` (196-206).

## 19. Ground colour maps (`townGround.ts`, `fieldGround.ts`)

- `GAME_TOWN_GROUND`:
  - A world-wide premultiplied sRGB texture baked once per town (streets, pavements, junction pads, paving, water, farm fields) with alpha coverage.
  - Blended over the ground-tile colour by `game_townGround` while the town view comes in. Only set on the ground material during the town view, so the play camera keeps its shader.
  - Unpremultiply, `pow 2.2`, in-bounds mask.
  - Uniforms `game_townMap`, `game_townMapArea`.
- `GAME_FIELD_MAP`:
  - The big world's farmland texture: crop rows inside margins and hedges. The ground vertices are 2 m apart and can't draw field edges.
  - Same blend; always on (play and town view). Not in the SP.
  - Header note: with both maps the ground reads exactly WebGL2's 16 textures. That is the limit that shaped many decisions (shared mask, dome by uniforms) **and goes away on WebGPU** (16 sampled textures per stage is the default WebGPU limit too, `maxSampledTexturesPerShaderStage`; bindless/array textures or atlases avoid it).

## 20. Ghost + arrow (`ghost.ts`)

- Buy mode's red see-through copy of an item that can't be placed there.
- Its own tiny VS and PS, instanced (`instance_line1..4`).
  - Blinn-Phong diffuse only: sun `max(0, n·L)` + hemi, × (1, 0.45, 0.42) + 0.25 grey, clamped, × vertex colours (`GAME_GHOST_COLORS`), `pow 2.2`.
  - No environment, lamps or fog. Alpha `gameGhostAlpha.x` (a vec4 written in place, no allocation). No depth write. Uses the front normal on both sides.
  - Uniforms `gameGhostSunDir/Sun/HemiDir/Sky/Ground/Alpha` (ghost.ts:5-21, 80-134).
- Arrow: unlit `gameArrowColor` (linear rgba), alpha blended (136-161).
- Trivial in WGSL.

## 21. Build FX (`buildFx.ts`)

- Build mode's rings on the floor plus sparkles and dust, in **one instanced quad draw**.
- Per instance (reusing the 3 matrix columns as data): line1 = centre + size, line2 = colour (gamma) + alpha, line3 = angle + kind (0 ring, 1 sparkle, 2 dust).
- Rings lie flat in world space; particles are view-space billboards rotated by the angle.
- All 3 textures (`gameFxRing/Sparkle/Puff`) are sampled outside branches, then `select` (WGSL uniformity).
- **One premultiplied blend for all three kinds**: a sparkle outputs alpha 0, so it is additive; rings and dust output alpha, so they are over-blended.
- `pow 2.2` to linear (buildFx.ts:5-21, 105-139).

## 22. Post: image processing, FXAA, tone map (`post.ts`)

- **IMAGE_PROCESSING** (post.ts:75-140), Babylon's `applyImageProcessing` order:
  1. exposure,
  2. vignette, multiplied before tone mapping (`gameVignette1/2`, power in `.w`),
  3. **ACESFitted** (Hill/BakingLab matrices + RRT/ODT fit, without PlayCanvas's 1/0.6; 35-74),
  4. gamma `pow(1/2.2)` + clamp (not the sRGB curve),
  5. contrast (<1 mix to 0.5; >1 mix to smoothstep),
  6. analytic colour curves (neutral, positive and negative vec4s by a luma band, then saturation in `.a`).
  - **Every step always runs, uniform-driven**, so look changes are live with no compiles. The uniforms come from `shared/imageProcessing.ts`, fed by `LOOK` (§24).
- **composeChunks** (160-190):
  - Hosts image processing in PlayCanvas's compose pass on the linear scene colour, with the compose's own tonemap NONE, vignette off and LUT off.
  - Then the clamp (or `max(0)` when going to FXAA, which reads it as half-float unclamped).
  - Then the night grade (`pc/nightGrade.ts`, out of scope; `GAME_NIGHT`).
  - Then it re-linearises (`pow 2.2`, or exact `gameSrgbDecode` when the target is not engine-gamma), because the compose encodes after.
  - Options: `imageProcessing` (off for diag views / `?diag=linear`), `night`, `toFxaa`.
- **FXAA 3.11 quality 12** (195-368, verbatim Babylon/Lottes):
  - The 8 neighbour coordinates are computed in the PS, not as varyings. Early exit when range < threshold, except under `MALI`.
  - Then the night grade (clamped) and the optional sRGB decode for sRGB targets (`GAME_SRGB_TARGET`).
  - Order: image processing → FXAA → grade.
- **PAGE_TONE_MAPPING / pageToneMapping(contrast)** (553-592): dev pages and previews do exposure + ACES (+ a contrast constant baked in) per material.
- **SRGB_DECODE**: the exact piecewise curve.
- **SSAO / contact shading** (`post.ts` CONTACT, out of scope) feeds `ssaoTexture`, which the lit shaders read (§4). Quality: `contactShading` off on Low (quality.ts:201, 250).
- **MSAA**: Low 1, Med/High 4 (quality.ts:250-252). On WebGL2 it was most of Medium's GPU time (quality.ts:45).
- **wgpu**:
  - One fullscreen compute or fragment pass for image processing + grade.
  - The ordering and `pow 2.2` gamma (not sRGB) must match.
  - FXAA ports directly, using `textureSampleLevel` everywhere.
  - Swap chain: write display-encoded values to a `bgra8unorm` (non-sRGB) surface, as today.

## 23. Diag views (`diagView.ts`)

- `?diag=albedo|normals`: `endPS` is replaced by the base colour (BASE, gamma, no fog or tone map) or by the game-space normal `n*0.5+0.5`.
- **`GAME_DIAG_SURFACE`** is used *in production* by the tree-impostor bake (commit 9093df7a2). The impostors are baked at load (8 sides × 2 heights; colour by day and night, normals, surface) with this define and the albedo/normals diag. The surface picture is (AO, gloss, leaf tint share = vertex alpha under `GAME_WIND_TINT`).
- The renderer also drops tone mapping and the grade when a diag view is active (`diagViewActive`).
- → On wgpu, keep a G-buffer-like "bake" pipeline variant for impostors. The debug views come cheaply as an output-mode uniform.

## 24. Look data (`render/look.ts`) and tuning (`render/tune.ts`)

- **LOOK** (look.ts:82-118) is pure data the renderer interpolates:
  - 13 time-of-day `LightKey`s (hours 0, 4.8, 5.6, 6.4, 7.5, 9.5, 13, 16.5, 18, 19.2, 20, 21, 24; NIGHT shared). Each key has: `sun` intensity + `sunColor`, `sky` hemi intensity + `skyColor`/`groundColor`, `env` (IBL scale), `clear` (horizon/fog/dome bottom), `zenith`, `exposure`, `lamps` (0..1).
  - Globals: `sunHeight` 0.8, `contrast` 1.1, `exposure` 1.05, `saturation` 14, split toning (highlights hue 38 / density 18, shadows 222 / 26), `nightGrade` 0.85, `vignette` 0.8, `fog` 0.0032, mood marker colours ×5, `windowGlow`/`lampColor` #FFC27A.
  - Colours are sRGB hex; intensities are PBR units.
  - Tuning notes are in the comments: the "sunset rule" (only the direct sun warms), and the 2026-11-12 day keys, where env 0.67–0.72 vs 0.61–0.66 decided whether indoor whites dropped 4–11/255 at midday (look.ts:60-63, 72-77).
- **tune.ts**:
  - `?tune=group.path:value;…` replaces constants at module load, in dev and bench builds only (`DEBUG_HOOKS`).
  - Groups: look, key.<h>, night, lawn, ground, flowers, patches, shade, clouds, house, street, leaves, room, lampShadows, water, contact, contactLight, contactShadow, floor, cars, plus manifest entries via `tunedEntry` (`material.floor.wood.color:…`).
  - `tools/bench/play.mjs --sheet` relies on it.
  - Because the shader constants (WATER, LAWN, CONTACT_DIRECT) are baked into the shader text at build time, a tune means a different program.
  - → In Rust, keep it as a dev-only override table applied before pipeline creation. Better: move the tuned shader constants into a uniform "look constants" block so the sheets don't recompile.

## 25. Pipeline and shader-key hygiene (`shaderKeys.ts`) — perf fixes to preserve in spirit

- (a) Unlit materials got two cache keys for the same code (`lightMaskDynamic` leaked from the previous material), so mirror glass, lamp glows and light pools **recompiled mid-play**. Forced to true (shaderKeys.ts:4-9, 44-61).
- (b) Non-interleaved meshes had vertex-format hashes that included per-vertex-count offsets, so **every mesh with a different vertex count made its own WebGPU render pipeline** (walls rebuilt per wall mode = one more pipeline). The offsets are now excluded from the hash on WebGPU (10-17, 62-73).
- → On wgpu: pipelines are keyed by (shader permutation, vertex layout *shape*, blend/depth/cull/MSAA state) only, never by buffer offsets. Prefer **one vertex layout** (or vertex pulling from storage buffers) for all static meshes, so the permutation count is set by features alone.
- **Warm-up**: impostor cards and spot-shadow shaders are pre-drawn during "Warming up" so the first use doesn't hitch (commits 9093df7a2, c088ccddc). → Create all pipelines up front (wgpu `create_render_pipeline` is synchronous; consider async creation or a pipeline cache).

## 26. samplerCheck.ts (dev only, WebGL2 only) → DROP

- Hooks `getProgramParameter(LINK_STATUS)` to count active samplers per program against `MAX_TEXTURE_IMAGE_UNITS` (16) and logs programs at or past the limit (`window.__samplers()`).
- WebGPU equivalent: none needed. Validate the bind-group layout against `maxSampledTexturesPerShaderStage` at pipeline creation.

---

## 27. WebGL2-only branches and workarounds to drop

- Every `glsl:` block (about half of every shader file).
- `samplerCheck.ts` entirely.
- The `shaderKeys` WebGL2 path.
- The `MALI` FXAA variant (WebGL-era; keep only if WebGPU on Mali is targeted).
- `webglMsaaSamples` (quality.ts:41-45).
- `?lights=forward` exists for Low's 4 forward lamps. Low on WebGPU could use the same clustered path with a lower light cap.
- Design workarounds forced by WebGL2's 16 texture units, which can be reconsidered:
  - room and windowless masks packed in one texture (materials.ts:131-135, 248-257),
  - the sky dome evaluated from uniforms in fog (fog.ts:48-53),
  - the pad mask instead of rectangles (ce273817e),
  - the ground at 14–15 of 16 units.
- The `uniform.`-prefix WGSL dialect and PlayCanvas preprocessor `#ifdef` in WGSL. Real WGSL has no preprocessor: use naga_oil/wesl composition, `override` constants, or Rust-side string assembly.

## 28. What is hard to rebuild on raw wgpu (summary)

1. **Bit-exact parity with PlayCanvas's standard lit model.** Many features hook into its intermediate terms: `dDiffuseLight`, `dSpecularLight`, `dReflection`, `litArgs_ao`, `combineColorEngine` with sheen/clearcoat layering, `getFalloffWindow`, env-atlas prefilter and its HQ sampling, SH ambient, Blinn vs GGX selection, `specularity`/F0 = 0.04, `glossInvert`, `opacityFadesSpecular`, `twoSidedLighting`. We must write our own lit core and verify it with golden images per preset and look.
2. **Permutation management** without a preprocessor: about 40 `GAME_*` defines. Use pipeline-overridable constants for cheap toggles (SOFT, cloud, finish layers) and real variants for structural ones (resident surfaces, grass, water, cutout, wall cut, town building).
3. **Clustered lights with per-lamp room ids and spot shadow atlas** (PCF3/5, cone fade), replacing PlayCanvas's clustered implementation.
4. **Alpha-to-coverage + MSAA + shadow-pass alpha test** for cutouts, wisps and cut shells.
5. **Residents**: skinning, morphs, sway and ease, all from a per-resident data row. This maps naturally to storage buffers and is easier than today, but it is the largest shader (~1,200 lines) to port with procedural parity.
6. **The removal of the z-mirror** touches every mask lookup: all `gamePos` calls, cloud UVs, the water normal sign (water.ts:148-152), the `skyDir` z flip, and the front-face winding.
7. **The per-frame global state** (~22 uniforms, 2 textures, pose and morph textures) becomes one frame uniform buffer plus storage buffers, ideally written straight from the sim's shared memory.
8. Things that would become **compute** for performance: grass blade culling and indirect emission, the instance `simShown` filter and resident culling, town-building and impostor culling, and the clustered light list.

