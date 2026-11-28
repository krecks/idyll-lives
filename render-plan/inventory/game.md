# Inventory: the game layer (`web/src/game`)

Scope: `web/src/game/**` (74 files, 37,989 lines), plus the UI controllers that drive it without being Svelte views
(`ui/newGame.ts` 387 lines, `ui/townedit/*.ts`, `ui/land/*.ts`: listed in interface.md, named here where they call in).
Paths are relative to `web/src/game/` unless they start with `ui/`, `render/`, `core/` or `tests/` (= `web/tests/`).
Line counts from `wc -l` at v0.9.0 (origin/main 281959669). Test files: 205 `*.test.ts` in `web/tests` (26 of them
`*.slow.test.ts`, run only with `SLOW_TESTS=1` / on tags); "tests:" lists every test file that imports the module.

**Verdict in one line:** ~30.6k lines (81 %) are pure, seeded, deterministic generator/editor/rule code that ports 1:1 to
Rust (and could merge into sim-core's crate graph, since the sim already parses its output); ~7.4k lines (host, session,
buildmode, menuScene, walk, input, bubbles, roomOverlay, landMode, gameData, townJobs, town.worker, menuStill) are glue
to DOM, Svelte stores, the renderer, the sim worker and browser APIs, and must be redesigned, not translated.

---

## 0. Cross-cutting facts a Rust port must keep

- **Bit-exact determinism is a contract.** A world code (`worldCode.ts`) must give the same world on every machine.
  `pmath.ts` (315 lines) re-implements `hypot sin cos atan atan2 acos asin exp log pow cbrt` after FreeBSD msun using
  only + − × ÷ √ (`pmath.ts:1-8, 31-309`), and eslint bans `Math.sin` & co. in the generator. Rust must port pmath
  as-is (do not use `f64::sin`/libm crate variants that differ in last bits), and match JS semantics everywhere else:
  `Math.round` is round-half-to-+∞ (Rust `round` is half-away-from-zero), `Math.imul`/`>>> 0`/`|0` in `noise.ts:20-117`
  (mulberry32, `hash`, `hashInt`) become `wrapping_mul` on `u32`/`i32`, JS `%` on negatives = Rust `%` (same), sort must be
  stable (`Array.prototype.sort` is; use `sort_by`, never `sort_unstable_by`), `Map`/`Set` iteration is insertion order
  (use `IndexMap`/`Vec`, never `HashMap` iteration), `toFixed`/`r2` rounding (`footprints.ts:18` `Math.round(v*100)/100`).
- **Pins.** `tests/classicWorlds.slow.test.ts:72-78` hashes `JSON.stringify(generateFromSpec(...))` (sha256, 16 hex) per
  classic kind/seed; other slow tests pin names/roads/plots (continuedPorts, countryBends, countryCorridors,
  motorwayFit...). A Rust port reproduces those pins only if it serialises numbers as JS does (shortest round-trip,
  `1` not `1.0`, `1e21` thresholds, `-0` → `0`) and keeps key order: write a JS-compatible number formatter (ryu + JS
  rules) or re-pin once with an agreed cut-over. Same for the town file the sim reads (`town.ts:1727` `assembleTown`;
  sim-core takes `meta` as `serde_json::Value`, `crates/sim-core/src/lot/mod.rs:155,232`) and the rendered grid identity.
- **Identity caches.** Hot paths memoise on object identity with `WeakMap` keyed by immutable arrays/drafts:
  `town.ts:546` (ground per `RoadPlan[]`), `footprints.ts:144`, `parking.ts:226,255` (`RoadIndex` per roads),
  `proposal.ts:187,423,445`, `motorway.ts:577,892` (segment grids), `townCheck.ts:104`, `housegen.ts:1536,2275`,
  `household.ts:247`, `openLots.ts:37`, `landEdit.ts:336`, `landMode.ts:112`, `menuScene.ts:74`; plus LRU
  `flats.ts:193` `kept`. Rust: key on `Arc` pointer (`Arc::as_ptr`) or give drafts/road sets a generation id; this is the
  main non-mechanical part of the 1:1 port.
- **Data shapes** come from `core/protocol.ts` (1,605 lines: `RoadPlan`, `NeighbourhoodDraft`, `WorldStructure`,
  `LotFile`, `WorldOptions`, `Rle`...) and `content/content.ts` (`Content`, `Templates` from `houses.json`,
  `housegen.json`, `base.json`). Port those as serde structs first; most game modules are functions over them.
- **Spatial helpers shared with the renderer** are imported from `render/shared` but are pure and belong with the
  generator: `render/shared/builtSurface.ts` (`BRIDGE_CLEAR`, `CUT_MAX/ENTRY_MAX/RETAIN_MAX`, `surfacePlots`, land
  grading used by `landFollow.ts:736` `gradeLand`), `render/shared/chunks.ts` (`distanceToRect`, `macro.ts` imports it),
  `render/shared/junctions.ts`, `render/shared/cars.ts` (only `hash`, `GARAGE_WIDTH/DEPTH` — `garage.ts:12`,
  `townRides.ts:13`, `gardenFences.ts:30`; move these constants out), `render/shared/characters/outfit.ts`
  (`GARMENTS`, `pickOutfit`: `household.ts:5`), `voice/voices.ts` (`household.ts:6`), `render/shared/birds.ts`
  (`BIRD_MODELS` list only: `streamPlan.ts:14`).
- **Threading today.** Generation runs off the main thread in `town.worker.ts` via `core/lazyWorker` (`townJobs.ts:244`,
  idle-stopped after a minute; `holdTownWorker` keeps it while the step-2 editor is open, because a fresh worker re-makes
  every house: city settle 1.7 s vs 0.5 s, M3, `townJobs.ts:299-305`). In Rust: the same code in a wasm worker (or
  `wasm-bindgen-rayon`), jobs superseded by a newer one (`Superseded`, `townJobs.ts:278` `editTown` keeps only the
  newest edit), abortable (`AbortSignal` → a cancel flag checked between passes).

---

## 1. Pure modules (portable 1:1), by feature

Format: **module** (lines) — what for the player; how; in → out; deps; tricks; tests; Rust notes.

### 1.1 Maths, noise, masks (leaves)

- **pmath.ts** (315) — deterministic trig/exp/log (§0). `high`/`low` word access via a `DataView` (`pmath.ts:729`-style
  `bits`) → `f64::to_bits`. tests: `pmath.test.ts` (2 cases, checks against reference values). Trivial port; keep the code
  shape so diffs stay reviewable.
- **noise.ts** (121) — `mulberry32:20`, `forkable:26`, `pick:32`, `between:37`, `hash:42`, `valueNoise:49`, `fbm:66`,
  `ridged:79`, `clamp/clamp01/smooth/smoothstep/lerp/hashInt:96-117`. Shared with the renderer's landscape
  (`render/shared/nature.ts`) so drawing and generation agree. tests: 16 files import it (placeLots, seededPeople,
  floorings, landBrush, faces, paving, moveIn, flats, streetTool.slow, land, tagLayout, driveways.slow, townEditor,
  editLots, buildFromUses.slow, motorway.slow). u32 wrapping arithmetic.
- **landMasks.ts** (193) — Douglas-Peucker `simplify:17`/`simplifyRing:40`, `chaikin:50` smoothing, cell-mask
  `outlines:87` (marching outline on 8 m cells), polygon `rasterize:150` to 1 m tiles, run-length `rle:170`/`unrle:185`.
  Used by macro (water, countryside) and landEdit (paint → `WorldZone`). tests: 13 files (worldOptions.slow,
  editSettle.slow, landBrush, landMode, zoneTool, relaidTown.slow, landFirst.slow, editVillages.slow, useBrush,
  streetTool, editStreets, editLots, buildFromUses.slow).
- **footprints.ts** (172) — polygon helpers: `signedArea2:21`, `ccw:31`, `rectFrom:36`, `overlaps:43` (SAT),
  `toOutline:65`, `tilesOf:77`, `facesRoad:113` (within `FACING` 15° `:13`), `fillPoly:147`. Cache: road lengths per
  roads array (`:144`). tests: none direct (covered via townCheck/dense through townEditor, editLots...).
- **centre.ts** (270) — a main town's high street (≤180 m) and square (`chooseCentre:69`, `narrowCentre:152`,
  `densestCentre:211`, `outline:224` tried at bands 32/24/18/12 m `:15`, `centreDensity:251`). tests: none direct
  (classicWorlds.slow pins cover it).

### 1.2 Roads and networks

- **roads.ts** (1,254) — road shapes `through/branch/loop/ring/roundabout/crossing/lane:384-478` as Catmull-Rom curves
  sampled every metre (`curve:42`, `resample:118`, `evenly:487`); geometry queries `nearest:301`, `nearestOn:329`,
  `segmentCross:365`, `sharpestTurn:275`, `sideBySide:146`; rules `clearOf:582`, `roomAt:611`, `bends:556`,
  `connect:716`, `crossStreet:789`, `trimJoins:1071`; rasters `rasterRoads:821`, `roadMask:857`, `walkerBlocked:869`;
  spatial index `segmentGrid:218` (`SEG_CELL` buckets) and `RoadIndex:915`/`roadIndex:1039` (nearest-road queries, the
  hot path of lot placement); bridges/decks `bridgeSpans:1177`..`passesOver:1216`; exits `roadExits:1168`.
  tests: 33 files incl. roads, roadHierarchy, roadHierarchySurface, junctions, overpass, markings, sharpestTurn,
  roadKinds, motorway, builtSurface, editStreets, streetTool, zoneTool... (most imported module). Port first after pmath.
- **countryRouter.ts** (1,007) — country roads between areas over 8 m cells (`Cells:103` heights/water/woods), A*
  (`astar:242`) with steering (wide bends, no hairpins, `COUNTRY_TURN:68`, grade `COUNTRY_GRADE:78`), shares a road it
  runs along (`CountryRouter:475`). Deterministic, no randomness. tests: motorway, roadKinds, countryBends.slow. Rust: a
  `BinaryHeap` A* — tie-breaking must equal the JS heap's order to keep pins.
- **motorway.ts** (1,074) — one motorway edge to edge: best of `CANDIDATES:47` cubic curves scored by cut/fill, water,
  town distance (`routeMotorway:486`), profile within grade (`profileOf:239`), overpasses (`crossings:742`), half-diamond
  junction (`halfDiamond:902`), `finishMotorway:787`, `motorwayProblems:1010`. Caches segment grids per curve (`:577,892`).
  tests: motorway.test, motorwayFit.slow, motorway.slow.
- **oneway.ts** (328) — one-way pairs kept only where every car road stays strongly connected: Tarjan-style
  `stronglyConnected:26`, `cutOffRoads:43`, `oneWayCut:55`, `newlyCutOff:63`, `endMeets:73`, `oneWayPairs:281`.
  tests: oneway, oneway.slow, connectedStreets.slow, editStreets.
- **bridges.ts** (535) — bridges over the wet mask: `wetSpans:68`, `bridgeable:128` (≤45 m straight, no junction/lot),
  `deckSpanOf:243`, `bridgeFits:360` (turn up to 50° to cross squarer), `crossWater:451`, `withBridge:502`. tests:
  bridgeSpans, editStreets.
- **landPieces.ts** (225) — dry-land pieces a shaped land's water cuts (`dryPieces:43`, flood fill on 8 m cells) and
  bridge sites between them (`bridgeSites:154`). tests: landPieces.
- **landBridges.ts** (78) — Build mode's Land tab: water a stroke lays across a road bridges it in place
  (`bridgesOrWhy:56`, `withBridges:66`, `bridgesMeta:76`). tests: landBridges.
- **parking.ts** (293) — car parks and verge bays, nose-in bays kept off driveways by the sim's own rules
  (`MOUTH_CLEAR` 7 m `:22`, `DRIVE_CLEAR` 2.5 m `:24`, held to sim-core `cars/parking.rs` by `tests/parkingRules.test.ts`),
  `carParkAt:60`, `vergeParking:152`, `clearOfDrives:283`; caches per drive set and roads (`:226,255`). tests:
  parkingRules, paving. Rust: share the constants with sim-core directly (removes a mirror test).

### 1.3 World and town generation

- **world.ts** (1,314) — the nine places (country, farm, seaside, lakeside, river, mountain, forest, heath, island) and
  options → `WorldSpec` (`specOf:1135`, `optionsFor:1118`, `WORLDS:514`, `CLASSIC:603` legacy kinds), town shapes
  (`highStreet:235`, `crescentTown:246`, `crossroads:277`, ..., `clearing:384`), sizes (`TOWN_SIZES:893`,
  `LAND_SIZE:912`, `townFits:929`), names/taglines (`worldName:1232`, `streetNames:1245`, `avenueName:1278`,
  `worldTagline:1304`). tests: worldCode, newGameFlow, landPlan, editStreets, editBuildup + 12 slow files; also
  `tests/support/classicWorlds.ts`.
- **worldOptions.ts** (115) — the option rows step 1 shows and the bench flag parser (`OPTION_FIELDS:22`,
  `parseOptions:84` for `?options=town:city,...` / `--options`), kept apart so bench tools needn't load the generator.
  tests: worldOptionChoices.
- **worldCode.ts** (105) — the shareable world code `place-flags-seed[-townSeed[-peopleSeed]]`, base 36
  (`writeCode:59`, `readCode:71`), e.g. `river-mhs-k2x9q`. Used by step 1's field and `?code=`. tests: worldCode (7).
  Trivial; base-36 parsing must accept exactly what `parseInt(x, 36)` accepts.
- **macro.ts** (3,199, largest) — the whole world from a spec: land first (`planLand:180`, `landDraft:159`: size, water,
  mountains, town site; step 1), then `layOn:171`/`generateFromSpec:407` (step 2): main town, 5-7 hamlets ≥170 m apart
  (`putHamlet:2156`, `hamletFits:2184`), country roads (countryRouter), farmsteads/cottages along them
  (`alongCountryRoads:3004`), woods, meadows, orchards, outdoor places reached by trails (`trailTo:3145`), named places
  (`putPlace:2233`, `namedLots:2258`, `farmShops:2287`), parking (`parkingFor:267`), bridges/decks (`deckOf:2862`),
  terraces (`terraceRows:2969`), the motorway, one-way pairs, the dense pass. Each pass draws from its own seeded stream
  so one pass changing leaves the others alone. tests: 18 files (classicWorlds.slow pins, landPlan, waterFlow,
  roadKinds, bridgeSpans, editStreets, useBrush, countryBends.slow, countryCorridors.slow, motorway(.Fit).slow,
  continuedPorts.slow, relaidTown.slow, gardenFences.slow, driveways.slow, landFollow.slow, editSettle.slow,
  editVillages.slow). Cost: "a big world takes seconds" (`townJobs.ts:3`). Rust: largest single port, mostly loops over
  `Vec`s; keep the stream split (`forkable`) exactly.
- **town.ts** (2,002) — neighbourhood generation and assembly: house templates (`loadTemplates:312`, `houseTemplate:350`,
  `generatedHouses:368`, `primeHouses:373` cross-thread house cache), plots turned to face their road (`turner:397`,
  `turnOnto:430`), `Ground:549` (what is taken; per-roads cache `:546`), `lotAt:633`, `LotPlacer:814` (frontage
  placement with driveway test `driveway:1077`, `DRIVEWAY_MIN_WIDTH:1062`), `generateWorld:706`, `wantedLots:754`,
  `layoutTown:1163` (furnished lot layout: floors, paths, fences, rides), `frontPorch:1516`, `dropCrowdedTrees:1551`,
  `assembleTown:1727` (the town file the sim loads), `lotPaving:1932`. Times its houses (`generateStats:691`,
  `performance.now` `:354` → `std::time`/`web_time` or drop). tests: 47 files (most of the suite goes through it).
- **housegen.ts** (2,521) — every neighbour's house from `housegen.json`: class by lot size, guillotine room split,
  door tree from the entrance (no way through a bedroom), stairs/upstairs hall/basement, furnishing
  (`generateHouse:424`, `fitLot:684` lot cut to snug/roomy/big garden, `generateFlat:2241`, `stairHall:2441`,
  `placeFloor:2488`, `objectInfos:359`). Caches `:1536,2275`. tests: flats, treeCrowns.slow, householdBeds,
  `tests/support/content.ts`; mostly indirect via town.
- **flats.ts** (661) — buildings of flats (`flats:<seed>:<storeys>:<wide>[:p]`), flats over a place (`over:...`), real
  floors over offices (`floorsId:120`); `flatsFor:159`, `flatsOverFor:171`, `flatsTemplate:212`, LRU `kept:194`, timing
  `flatsStats:105` (`performance.now` `:215-232`). tests: flats, homes, editBuildup, townEditor.
- **floorings.ts** (79) — floor covering per room kind by weight, entry hall never the living room's (`floorPicker:45`,
  `laidFloors:70`). tests: floorings.
- **pathLooks.ts** (35) — front path/drive material by house class (`pathLooks:27`). tests: paving.
- **gardenFences.ts** (473) — picket/hedge/farm rail enclosures per back garden, gates, shared sides once
  (`townFences:99`, `fenceRuns:449`). tests: gardenFences.slow.
- **townRides.ts** (215) — bikes/scooters per household and where they stand on the lot, reachable from the street
  (`ridesFor:45`, `placeRides:115`). tests: townRides.slow.
- **surfaces.ts** (328) — sim-core `surface.rs` rules mirrored for previews and house layout: things on tops, seats at
  tables, approach tiles (`onTop:133`, `fitOnTop:144`, `freeSpots:177`, `approachTile:288`, `facedTable:312`). tests:
  overhang, townRides.slow. Rust: call sim-core's own `surface.rs` instead (deletes a mirror).
- **places.ts** (281) + **placeLots.ts** (145) — civic places (`CIVIC:56`) and zoned kinds (`ZONE:89`), hours
  (`HOURS:106`, `hoursFor:126`), names (`namerFor:158`, `placeName:262`), area sizes; as lots (`placeTemplate:42`,
  `placeUnit:76`, `slotPlace:119`). tests: placeLots, placeLots.slow, editBuildup, buildFromUses.slow.
- **dense.ts** (564) — the dense pass: shops/cafés/flats/offices shoulder to shoulder in the centre, terraces and tight
  homes elsewhere (`DensePass:123`, `rowHouse:497`, `raisePlaces:511` flats over shops). tests: none direct (via
  editBuildup, buildFromUses.slow, pins).
- **uses.ts** (186) — step 2's zones as 4 m cells, RLE (`USE_CELL:14`, `USE_KINDS:17`, `packUses:79`, `usesHash:131`,
  `layoutHash:156`). tests: uses, zoneTool, useBrush, useOverlay, newGameFlow, townEditor, buildFromUses.slow.
- **proposal.ts** (599) — step 2's proposed layout (`proposalOf:150`), uses read back from a built town (`usesOf:59`),
  frontage stretches (`stretchesOf:240`, probes 6/10/14/18 m `:26`), `greenSpots:351`, `hatched:361`, live summary
  (`usesSummary:437`). Caches `:187,423,445`. tests: buildFromUses.slow.
- **build.ts** (1,123) — step 3's Build: untouched layout → the generator's town as is; else clear and refill changed
  cells (+20 m), area by area, each step from its own stream (`buildFromUses:1100`, `layOutUses:552`,
  `PROPOSAL_SEED:75`). tests: buildFromUses.slow only.
- **townPreview.ts** (165) — a draft → `WorldStructure` for the menus' 3D preview without the sim (mirrors sim-core
  `view.rs`; `previewWorld:18`, `townCentre:159`). tests: renderData.slow, townJobs.slow, connectedStreets.slow,
  editSettle.slow, landFollow.slow. Rust: should become the sim's own `view.rs` called on an unsimulated town (deletes a
  mirror).
- **townCheck.ts** (570) — town problems hard/soft (network connected, ways out, courts, hairpins >70°/40 m, side-by-side
  roads, residents cap, names unique, one-way cuts...; `townProblems:564`). Half a second on a city (M3,
  `townJobs.ts:59`). tests: landBrush, townEditor, editLots, editStreets; also `tools/worlds/sample.ts`.

### 1.4 Land (height field, brushes, settling)

- **land.ts** (328) — height + water every `LAND_CELL` m, cover every `COVER_CELL` m (`:20-31`), river flow codes
  (`flowOf:83`), `heightAt:105`, `landHash:123` (fingerprint keys step 1), base64 tile codec (`encodeLand:167`,
  `decodeLand:200`, `tilesOf:153`: a stroke sends only touched tiles). tests: 21 files (land, landBake, landBrush,
  landSurface, waterFlow, shapeLandMeta, profileOf, streetChunks, builtSurface...).
- **landBrush.ts** (710) — one stamp of each tool: falloff `(1-(r/R)²)²` (`falloff:178`), raise/lower/smooth/river/lake/
  sea/mountain/cover, `free` mask (0 on built land), `settleWater:584`, point brushes ≤`POINT` m (`:39`),
  `placeMountain:682`. tests: landBrush (34), landTools.
- **landEdit.ts** (907) — `LandEditor:331`: strokes with undo/redo (32 strokes / 16 MB, `:23-24`), built land held off
  (aprons `:43-47`), stroke → sim water tiles, zones (`landZones:200`), price; `applyLand:844`, `surveyDraft:866`; the
  headless `window.__land` stroke API (`:463`, installed by debug code, not here). tests: landBake, landBrush, waterFlow,
  landMode, editStreets + 5 slow. Rust: undo snapshots as `Vec<f32>` rects; the 16 MB cap is a byte count.
- **landFollow.ts** (1,137) — a town that follows its slopes: `seedBare:755` (step 1 heights), `gentleUnder:943`
  (≤6 % tilt `GENTLE_TILT:27`), `settleLand:308`, `settleEdit:389` (every step-2 edit), `gradeLand:736` (roads/lots graded
  via render/shared/builtSurface), `smoothHeights:890`. tests: editSettle.slow, connectedStreets.slow, streetTool,
  townJobs.slow, landFollow.slow.

### 1.5 Step 2 town editor (`edit/`) — each edit a pure `draft → Edited` (`edit/edited.ts:16`)

- **edit/edited.ts** (16) — result type `{draft, cleared, notes?, made?} | {refused}`. tests: 8 files.
- **edit/history.ts** (86) — undo/redo of drafts, 50 kept (`HISTORY_MOST:10`, `TownHistory:12`). tests: newGameFlow,
  newGameReport, editBuildup, editSettle.slow.
- **edit/ground.ts** (189) — the generator's `Ground` rebuilt from a draft; road-dependent part cached per road set, lots
  on a copy (`townGround:79`, `frontOf:99`, `entriesOf:114`, `withoutBays:181`). tests: 8 files.
- **edit/streets.ts** (1,258) — draw a street/lane/avenue/country road/footpath, one-way, snapped in a T within `SNAP`
  m (`:86`), ≥35°, bridged over water; `drawStreet:640`, `changeKind:793`, `removeRoad:1159` (motorway whole),
  `rename:1220`, `cutTrails:962`. tests: editStreets (48), streetTool, roadKinds, townEditor, editBuildup + 3 slow.
- **edit/lots.ts** (751) — add/move/fill/remove lots, swap places, renumber houses (`addLot:413`, `moveLot:437`,
  `fillStreet:463`, `swapCivic:632`, `renumber:695`, `removeLots:733`); lots keyed by position (`lotKey:90`) so people
  streams stay stable. tests: editLots (12), townEditor, editBuildup + 4 slow.
- **edit/buildup.ts** (411) — build a street up with the dense pass / clear it / add a civic place (`buildUp:237`,
  `clearBuildings:333`, `addCivic:353`). tests: editBuildup (15), editBuildup.slow.
- **edit/uses.ts** (210) — zone brush strokes (`paintUses:165`), no settle needed (`needsSettle:201`), `roadReach:111`.
  tests: useBrush, buildFromUses.slow.
- **edit/villages.ts** (1,115) — place/move/remove a hamlet as the generator would, routed by countryRouter
  (`placeVillage:645`, `moveVillage:890`, `removeVillage:1073`); `canPlaceVillage:323` runs every pointer move, <5 ms
  (cells once per land, road bounds once per roads: `:318-322`). tests: editVillages.slow, buildFromUses.slow.
- **edit/checked.ts** (73) — the town-check subset of a town file without furnishing every house (`checkedTown:21`,
  `editedProblems:65`). tests: 5 files.
- Drivers (UI side, pure TS too): `ui/townedit/{settle,streetTool,zoneTool,lotTool,villageTool,selectTool,removeTool,
  pick,ghosts,problems,checkJob,layoutApi}.ts`, `ui/townedit/check.worker.ts`, `ui/newGame.ts` (five-step keys:
  land/town/build/people keys decide what must be remade; tests: newGameFlow).

### 1.6 People, money, homes

- **household.ts** (671) — Create a Sim data: hair styles, face channels, random/seeded looks (`lookFromSeed:448`),
  names, voices (`draftVoice:367`), ages/stages (`lookAtAge:633`), households → sim spawns/bonds
  (`householdSpawns:606`, `householdBonds:625`), problems (`householdProblems:585`). Deps: outfit and voice presets
  (pure data). tests: 13 files (seededPeople, faces, moveIn, householdBeds, placeLots, townEditor + 7 slow).
- **people.ts** (574) — the town's households from seeded streams: `populate:239` (step 3, leaves a quarter for sale),
  `offered:281`, `fillPlan:353`/`fillTown:461` (Move in, cap `FILL_CAP:61`, tiers `tierFor:99`), `neighbourBonds:492`,
  `rehouse:570`. Measured: a full seaside town ran ~1,340 ticks/s CPU (M3 Pro, 2026-11-20, `people.ts:89-93`), room at
  10×. tests: seededPeople, householdOffer, moveIn, townEditor, homes.
- **wealth.ts** (117) — jobs, weekly pay, savings by age (`savingsOf:98`, `householdFunds:109`). tests: wealth.
- **price.ts** (128) — home price = land + house floor + furniture; flats cheapest (`homePrice:126`, `FLAT_FLOOR:55`).
  tests: price, flats, flatHome, chosenBuilding, townEditor, homes.
- **staff.ts** (104) — vendor/shopkeeper looks and uniforms, opening hours (`staffResidents:71`, `openAt:92`). tests:
  staffUniform.
- **openLots.ts** (52) — which lots may be drawn open (home, a lot one of yours is on, "Look inside"; flats per plot)
  (`mayOpen:29`). tests: openLots.

### 1.7 Build-mode rules without the sim (sim re-checks everything)

- **garage.ts** (125) — garage placement/fit, free or at the driveway end (`freeGarage:36`, `garageFits:107`). tests:
  garage. Mirrors sim-core `garages.rs`.
- **porch.ts** (192) — porch over a ground-floor door, pieces (post/canopy/step), fit, preview boxes (`porchAt:117`,
  `pieceFits:141`, `porchBoxes:166`). tests: porchTool, townRides.slow. Mirrors sim-core `porches.rs`.
- **flatBuild.ts** (31) — what the sim refuses in a flat, by tool (`flatRefuses:26`); imports only a type from
  `ui/state.svelte`. tests: flatHome.
- Rust: garage/porch/surfaces/flatBuild are mirrors of sim-core rules; in a Rust client call sim-core directly (same
  crate graph), deleting ~680 lines and the mirror tests' reason to exist.

### 1.8 Small pure state/logic used by the live game

- **speed.ts** (96) — chosen speed vs holds (`loading|menu|build`), super speed 30×/60× (`SUPER_SPEED:19`,
  `GameSpeed:23`); `performance.now` only as a default arg (`:73,92`). tests: speed (13), tickRates.
- **uiUpdates.ts** (97) — `UiMirror:29`: applies the worker's change-only HUD updates keeping unchanged objects (so
  Svelte keyed blocks skip them). tests: uiUpdates. Rust: becomes the UI state store's diff application; object identity
  → per-row version counters.
- **tagLayout.ts** (174) — screen placement of lot tags by rank, nearest free spot, max `MOST_HOMES` household tags
  (`layoutTags:83`, `tagOrder:62`). tests: tagLayout (6), townTags.
- **streamPlan.ts** (215) — what to download first (viewed house's models, textures, residents) then the rest, ranked by
  camera (`gameAssetPlan:102`, `streamRanks:164`, `parseAheadFiles:191`, `gameDataUrls:92`). Deps: asset registry
  (pure). tests: streamPlan.
- **director.ts** (280) — the auto-camera: scans the snapshot every 250 ms (`SCAN_MS`, `:50`) for moments
  (conversation, fight, kiss, new object used, guest) and asks for shots; holds 12-30 s calm / 7-18 s lively, cut-in if
  30 more important after ≥4 s (`director.ts:39-49`), `Director:51`, `update:124`. Imports only types from
  `render/types`. tests: none. Pure; portable.
- Pure helpers inside impure files (split them out when porting): `walk.ts` `moveDir:27`, `inFront:52` (tests: walk);
  `input.ts` `routeKey:178`, `menuKey:195` (tests: keys, 8); `roomOverlay.ts` `scoreColor:27`, `roomName:36`,
  `weakest:43`; `buildmode.ts` `addedObjects:1934`, `liveAdded:1940`, `placeEffect:1949`, `editFeedback:1958`
  (no tests); `townJobs.ts` `runTownJob:144` (the job switch itself is pure; tests: townJobs.slow, seededPeople,
  newGameReport, landFollow.slow, editSettle.slow, landFirst.slow, buildFromUses.slow, support/content).

**Pure modules with no direct test file:** footprints, centre, dense, director, plus buildmode's pure helpers. They are
covered only through slow pins/integration tests; give them golden tests (record TS outputs as JSON fixtures) before
porting.

---

## 2. Impure modules (DOM / Svelte / renderer / sim bridge / browser APIs) — redesign

- **host.ts** (477) — `GameHost` singleton (`host:477`): owns the `<canvas>`, overlay `<div>`, veil, and the one
  long-lived renderer (`rendererFor:423`, recreated with a fresh canvas when the backend/preset changes, `:142`); shows
  the menu town (`showTown:157`/`hideTown:181`); prepares sessions in the background keyed by request
  (`requestKey:370`, `prepare:202`: one session at a time, warm-up deferred while behind menus), `start:271` flies into
  the lot (same town) or fades the veil (save), `release:319`, `saveAndReload:347`, `basicReport:358`, `perfSample:382`,
  `measureGpu:390`, `cover:398`; lazy-loads `session.ts` as its own chunk (`loadSessionCode:56`) so menus don't wait.
  `reducedMotion:473` (`matchMedia`). Deps: PlayCanvasRenderer, settings/app/state Svelte stores, debug/*, voice.
  tests: none. Rust: an `App` struct owning the wgpu `Surface`/device; code-splitting has no wasm equivalent short of
  separate wasm modules — likely not needed (one module, lazy init).
- **session.ts** (2,518; 67 browser-API hits) — one game: starts the sim worker (`SimBridge.start`, `:297`, with the
  precompiled sim module from `gameData.compileSim`, 15 s wait `:146`), wires renderer, input, HUD, audio, voice,
  director, Build/Buy, Land tab, walk mode, autosave, streaming, debug hooks. One closure `openSession:228-2155`.
  Features inside:
  - `GameControls` (`:620+`): speed/pause, select/inspect/follow, go to lot, build/buy mode and tabs, catalog buy/sell/
    upgrade, undo/redo, storeys (`setStorey:413`, auto-follow storey with 8 s stay `:86`), wall modes, move-in, Create,
    debug report.
  - World updates (`bridge.onWorld/onUi/onLamps/onItems/onCurtains/onError/onFatal`): `renderer.setWorld`, edit
    feedback (dust/pop/sound), looks per resident (`giveLooks:1434`), staff rows, town map layer, portraits, first-frame
    warm-up (3 frames `WARM_FRAMES:138`, shader warm while covered), stream plan (`readAhead:593`, `fileRanks:598`).
  - Story/feed (`onStory:1625`, feed 12 s × 3 `:124-126`, journal 300 `:152`), slow-down at big moments, chimes.
  - Picking (`simAt:1755`, 32 px radius `:83`), pie menus (`openMenu:1774`: age/price/requires/staff-hours greying),
    item menus, social menus, building card on click past the lot.
  - Keyboard (`onKey:1989`): Space, 0-4 speeds, B/V/L modes, C/G/H tabs, W walls, E eyedropper, F follow, M, J, O, P,
    R/rotate, PageUp/Down storeys, Delete/Backspace, Tab next resident, F3 perf, F8 report, Esc chain; repeat only for
    `REPEATING` (`:154`); routing via `input.ts` `routeKey`.
  - Autosave (2 rotating slots, ≥1/min on hide/leave `:93, 1386-1403`), thumbnails 320×200 (`:89`) via
    `renderer.captureThumbnail`.
  - Frame loop (`:2196+`): `bridge.frame`, director update, bubbles/room tags placed after camera moves, fixed-step
    bench playback, devlog every few s, stats every 500 ms (`:84, 2161`), GPU timing only on demand (`?gpustats`).
  - Debug/bench hooks under `?debug`/bench builds: `__showPlot __world __send __items __places __lookInside __bench
    __sims __content __addFunds __customise __camera __controls __cars __lights __crash` (`:1200-1280`) and
    `window.__osw` (`:2456-2518`: simScreen, focusSim, stats, view, project, home, snapshotMinute, structure, townFile,
    send, sound, mix, soundOf, save, autosave, plan, objects, steps, watch, openings, wallLooks, floors, build, sims).
    `tools/bench/*.mjs` call these synchronously through Playwright: a Rust client must export the same names via
    `#[wasm_bindgen]` onto `window` (thin JS shim), returning plain JSON.
  - Perf tricks: renders on demand (`renderer.framesOnDemand`), defers the full-town stream until after reveal and the
    catalog pictures until the stream is quiet; hides the cutaway's 20-60 ms rebuild when unseen (`:406`); HUD restarts
    from a full update after a hidden tab (`:1402`).
  tests: none (only browser checks via `__osw`). Rust: split into `session/{controls,world,picking,keys,autosave,frame,
  hooks}.rs`; Svelte `game` store writes (`ui/state.svelte`) become a Rust UI-state struct the Rust UI reads.
- **buildmode.ts** (2,081; 11 DOM hits) — `BuildBuyInput:131`: Buy placement (fit, on tops, indoors, hanging, shade,
  `fits:579`), move/rotate/resize handles, Build walls/rooms/diagonals (press-drag-release or click-click, Esc/right
  cancel, `press:1763`/`release:1809`), doors/windows/gates as opening runs with resize handles (`pressOpening:1177`),
  paint faces/half walls (`hoverPaint:1564`), floor tiles, move room (`hoverMove:1684`), stairs, garage, porch,
  eyedropper (`pick:413`), live costs (`cost:1489`), flat limits; sends commands, the sim is the authority. Deps:
  Svelte `game` store, `ui/sfx`, `ui/buy/catalog`, renderer previews (`setHoverTile`, ghost meshes, handles),
  `render/shared/street`. tests: none (logic partly mirrored in garage/porch/surfaces tests). Rust: logic ports directly;
  replace store reads/writes and preview calls with a `BuildPreview` output struct the renderer consumes.
- **menuScene.ts** (626; 17 DOM hits) — the live 3D scene behind New game: show a draft (`show:125`, prepared preview
  cache `:74`), camera shots (`shoot:208`, `reframe:305`, nudge/zoom/pan/drag `:261-300`), lot highlights, DOM labels
  pinned to lots with stems (`pin:419`, `avoid:252` keeps them clear of panels via `getBoundingClientRect`), lot picking
  (`plotAt:406`), land brush cursor/ghosts/uses overlay (`:343-360`), land survey 100-160 ms (`:316`), menu still
  (`keepStill:173`); time of day per screen (`MENU_MINUTE` 18:20 `:26`). tests: none. Rust: labels become UI-drawn
  quads; pins/avoid become layout in the Rust UI.
- **menuStill.ts** (76) — main-menu picture kept in the Cache API, shipped fallback (`FIRST_STILL:24`), `localStorage`
  cleanup (`:66`). tests: menuStill. Rust: `web-sys` Cache/`CacheStorage` or OPFS.
- **walk.ts** (197) — first-person walk: WASD/QE keys, drag look, steers every 150 ms 1.2 tiles ahead
  (`:18-21`), `hold` command, F to use/talk (`facing`), own `requestAnimationFrame` loop and window listeners
  (`enter`). tests: walk (pure parts). Rust: fold into the main frame loop; input from the Rust event layer.
- **input.ts** (199) — `PointerInput:30`: click vs drag separation, hover throttled to one per animation frame, capture
  phase so a tool can take the press before the orbit camera. tests: keys (routeKey/menuKey). Rust: `winit`-style
  event pump over `web-sys` listeners; hover coalescing per frame is free.
- **bubbles.ts** (215) — speech/thought bubbles and subtitles as DOM over the canvas; per frame only `transform` written,
  only when moved, no per-frame allocation (`:1-9`). Deps: Svelte `game` store, renderer `project`. tests: none. Rust:
  draw as UI quads in the same pass (no compositor layer).
- **roomOverlay.ts** (132) — Build mode room-score tint (red→green) and DOM tags per room (`RoomOverlay:56`). Rust: a
  renderer tint uniform per room id + UI tags.
- **landMode.ts** (427) — Land tab: `LandEditor` over the land in view (surveyed through the renderer first time,
  `seed:144`), pointer → `LandStroke` (`ui/land/landStroke.ts`), each stroke/undo/redo sent as one `shapeLand` command at
  a time (`send:356`), refusal rolled back (`refuse:408`), Living charges/undo refunds. Pure parts: `wetChanged:45`,
  `flowTouched:61`, `landCommand:76`, `refusal:91`. tests: landMode (11).
- **gameData.ts** (51) — loads content + asset registry once; `compileSim:18` uses `WebAssembly.compileStreaming(fetch)`.
  Rust: content parse in Rust; the sim becomes a crate in the same wasm (or a worker module).
- **townJobs.ts** (359) + **town.worker.ts** (39) — job protocol `land|town|layout|build|edit|world|assemble|furnish`
  (`townJobs.ts:31-80`), worker via `LazyWorker` (`:244`), newest-edit-wins (`editTown:278`), abort signal, furnish
  ahead with a timer (`furnishAhead:332`, `setTimeout :344`), `keepHouses:357`. Rust: a worker running the same wasm
  with a `postMessage` of serde-encoded jobs (bincode/postcard instead of structured clone of big drafts), or threads
  with `SharedArrayBuffer` (the site is already cross-origin isolated for the sim ring).

---

## 3. What is hard in Rust (game layer)

1. **Bit-identical output vs today's pins** (§0): pmath port, JS rounding/sort/iteration semantics, JS number
   formatting for hashed JSON. Decide early: reproduce pins exactly (proves the port) then allow a re-pin.
2. **WeakMap identity caches** (~20 sites) → explicit generation ids or `Arc` pointer keys; easy to get silently slow
   (cache misses) rather than wrong — bench `canPlaceVillage` (<5 ms per move) and edit settle (0.5 s city) after porting.
3. **Mirrors of sim rules** (surfaces, garage, porch, parking constants, townPreview ≈ `view.rs`, flatBuild): in one
   Rust workspace they should call sim-core; that changes crate boundaries (sim-core must expose those as a library API).
4. **session.ts is one 1,900-line closure** mixing Svelte store writes, renderer calls and sim commands; the port is a
   re-architecture (event → state → render), not a translation. No unit tests exist for it, only `__osw`/`__bench`
   browser checks, which must keep their exact names and JSON shapes for `tools/bench`.
5. **DOM overlays** (bubbles, room tags, menu pins, tags via `tagLayout`) move into the Rust UI/renderer; their perf
   trick (compositor-only transforms) has to be matched by batching them into one draw.
6. **Off-thread generation** (seconds for a big world): needs a wasm worker with the full generator + content loaded once,
   job cancellation, and a cheap transfer format for drafts (today structured clone).
7. **Browser APIs** still needed via `web-sys`: Cache API (menu still), `localStorage`, `matchMedia`
   (reduced motion), visibility/pagehide (autosave), pointer capture, keyboard events, `performance.now`.

## 4. Pure module table (portable 1:1)

| module | lines | direct tests (web/tests) |
|---|---:|---|
| pmath | 315 | pmath |
| noise | 121 | 16 files (placeLots, seededPeople, floorings, landBrush, faces, paving, moveIn, flats, land, tagLayout, townEditor, editLots, streetTool.slow, driveways.slow, buildFromUses.slow, motorway.slow) |
| landMasks | 193 | 13 files (landBrush, landMode, zoneTool, useBrush, streetTool, editStreets, editLots, 6 slow) |
| footprints | 172 | — (indirect) |
| centre | 270 | — (indirect, pins) |
| roads | 1,254 | 33 files (roads, roadHierarchy, junctions, overpass, markings, sharpestTurn, roadKinds, ...) |
| countryRouter | 1,007 | motorway, roadKinds, countryBends.slow |
| motorway | 1,074 | motorway, motorwayFit.slow, motorway.slow |
| oneway | 328 | oneway, oneway.slow, connectedStreets.slow, editStreets |
| bridges | 535 | bridgeSpans, editStreets |
| landPieces | 225 | landPieces |
| landBridges | 78 | landBridges |
| parking | 293 | parkingRules, paving |
| world | 1,314 | worldCode, newGameFlow, landPlan, editStreets, editBuildup + 12 slow |
| worldOptions | 115 | worldOptionChoices |
| worldCode | 105 | worldCode |
| macro | 3,199 | 18 files (classicWorlds.slow pins, landPlan, waterFlow, roadKinds, bridgeSpans, editStreets, useBrush, 11 slow) |
| town | 2,002 | 47 files |
| housegen | 2,521 | flats, householdBeds, treeCrowns.slow (+ indirect) |
| flats | 661 | flats, homes, editBuildup, townEditor |
| floorings | 79 | floorings |
| pathLooks | 35 | paving |
| gardenFences | 473 | gardenFences.slow |
| townRides | 215 | townRides.slow |
| surfaces | 328 | overhang, townRides.slow |
| places | 281 | placeLots, placeLots.slow, editBuildup |
| placeLots | 145 | placeLots, placeLots.slow, buildFromUses.slow |
| dense | 564 | — (indirect) |
| uses | 186 | uses, zoneTool, useBrush, useOverlay, newGameFlow, townEditor, buildFromUses.slow |
| proposal | 599 | buildFromUses.slow |
| build | 1,123 | buildFromUses.slow |
| townPreview | 165 | renderData.slow, townJobs.slow, connectedStreets.slow, editSettle.slow, landFollow.slow |
| townCheck | 570 | landBrush, townEditor, editLots, editStreets |
| land | 328 | 21 files |
| landBrush | 710 | landBrush, landTools |
| landEdit | 907 | landBake, landBrush, waterFlow, landMode, editStreets + 5 slow |
| landFollow | 1,137 | streetTool, editSettle.slow, connectedStreets.slow, townJobs.slow, landFollow.slow |
| edit/edited | 16 | 8 files |
| edit/history | 86 | newGameFlow, newGameReport, editBuildup, editSettle.slow |
| edit/ground | 189 | 8 files |
| edit/streets | 1,258 | editStreets, streetTool, roadKinds, townEditor, editBuildup + 3 slow |
| edit/lots | 751 | editLots, townEditor, editBuildup + 4 slow |
| edit/buildup | 411 | editBuildup, editBuildup.slow |
| edit/uses | 210 | useBrush, buildFromUses.slow |
| edit/villages | 1,115 | editVillages.slow, buildFromUses.slow |
| edit/checked | 73 | editBuildup, editStreets, editVillages.slow, buildFromUses.slow, landFirst.slow |
| household | 671 | 13 files |
| people | 574 | seededPeople, householdOffer, moveIn, townEditor, homes |
| wealth | 117 | wealth |
| price | 128 | price, flats, flatHome, chosenBuilding, townEditor, homes |
| staff | 104 | staffUniform |
| openLots | 52 | openLots |
| garage | 125 | garage |
| porch | 192 | porchTool, townRides.slow |
| flatBuild | 31 | flatHome |
| speed | 96 | speed, tickRates |
| uiUpdates | 97 | uiUpdates |
| tagLayout | 174 | tagLayout, townTags |
| streamPlan | 215 | streamPlan |
| director | 280 | — |
| **total pure** | **~30,590** | |

Impure (redesign): session 2,518, buildmode 2,081, menuScene 626, host 477, landMode 427, townJobs 359, bubbles 215,
input 199, walk 197, roomOverlay 132, menuStill 76, gameData 51, town.worker 39 (= 7,397).
