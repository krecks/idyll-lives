# Tests: 205 test files and `snapshotLayout.ts`, one row each

Written by T-00 from `web/tests/` at origin/main 6ac1d3811 (205 `*.test.ts` plus the support file `snapshotLayout.ts`). Disposition: **port** (same cases, Rust test), **rewrite** (the rule is kept, the test is written against the Rust renderer's CPU rules or the Rust counterpart), **drop** (with the reason). Package = the work package of `RUST-PLAN.md` 8.3 that owns the Rust test; `W0-nnn` rows are the wave-0 units that already hold the port (done 2026-11-28 per section 8.1; W0-M reviews). Cases = the number of `test(` / `it(` lines in the file. Packages for rows outside wave 0 were chosen by the module under test and the package tables of 8.3; a package owner may move a row and says so in its `notes/<id>.md`.

Totals: 180 port, 24 rewrite, 2 drop; 1383 cases.

Of the 26 PlayCanvas-bound tests (`render-plan/inventory/app.md`): the 19 engine tests are the rewrite rows whose note begins "engine-bound" (S-11, R-18, R-04, H-04, R-14, R-13, R-06, S-01 with H-03, R-20); the 7 that only import a helper are `carWay`, `carRows`, `farNear`, `landSurface`, `neighbourGlass`, `skyMap`, `signals` (ported). The other 5 rewrites are not engine-bound: `async` (futures), `isolationWorker` (Rust service worker), `inferenceSchedule` and `llmRestart` (ORT-free schedule), `sampleWorlds.slow` (cargo bin). `.slow.test.ts` files stay slow: Rust tests behind the `slow-tests` feature. Goldens: `__snapshots__/{birds,buildFx,residents}.test.ts.snap` and `fixtures/babylon/*.json` become files read with `include_str!` (or `insta`); `fixtures/{junctions,realTown}.ts` become Rust fixtures.

| # | Test file | Cases | Disposition | Package | Rust home | Note |
|---|---|---|---|---|---|---|
| 1 | `async.test.ts` | 4 | rewrite | A-02 | `client-web (future helpers)` | both/within become future combinators; same cases |
| 2 | `bikeRide.test.ts` | 1 | port | W0-085 | `client/scene/src/char_vehicles.rs` | ported in wave 0 (done); W0-M reviews |
| 3 | `birds.test.ts` | 4 | port | S-09 | `client-scene/src/birds.rs` | .snap + Babylon fixture become files |
| 4 | `blend.test.ts` | 1 | port | S-03 | `client-scene/src/characters/` | pure; Babylon golden JSON kept as file where present |
| 5 | `boxGrid.test.ts` | 1 | port | W0-053 | `client/scene/src/box_grid.rs` | ported in wave 0 (done); W0-M reviews |
| 6 | `bridges.test.ts` | 7 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 7 | `bridgeSpans.test.ts` | 16 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 8 | `buildFromUses.slow.test.ts` | 7 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 9 | `buildFx.test.ts` | 2 | port | W0-069, W0-069 | `client/scene/src/build_fx.rs` | ported in wave 0 (done); W0-M reviews |
| 10 | `buildingDress.test.ts` | 11 | port | S-06 | `client-scene/src/street/` | pure |
| 11 | `buildingPick.test.ts` | 6 | port | S-06 | `client-scene/src/street/` | pure |
| 12 | `buildQuery.test.ts` | 3 | port | A-05 | `client-web/src/bundle.rs` | named in A-05 acceptance |
| 13 | `builtDump.test.ts` | 6 | port | S-08 | `client-scene/src/cars.rs` | pure |
| 14 | `builtSurface.test.ts` | 17 | port | G-03 | `client-worldgen/src/{built_surface,land_edit,land_follow}.rs` | pure; .slow under slow-tests feature |
| 15 | `cameraFollow.test.ts` | 3 | port | W0-063, W0-063 | `client/scene/src/camera_rig.rs` | ported in wave 0 (done); W0-M reviews |
| 16 | `carBodies.test.ts` | 5 | port | S-08 | `client-scene/src/cars.rs` | pure |
| 17 | `carDoors.test.ts` | 4 | port | S-08 | `client-scene/src/cars.rs` | pure |
| 18 | `carPaint.test.ts` | 2 | port | S-08 | `client-scene/src/cars.rs` | pure |
| 19 | `carRide.test.ts` | 1 | port | S-08 | `client-scene/src/cars.rs` | pure |
| 20 | `carRows.test.ts` | 9 | port | S-08 | `client-scene/src/cars.rs` | helper import of render/pc/engine only |
| 21 | `carShadowMap.test.ts` | 3 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 22 | `carWay.test.ts` | 9 | port | S-08 | `client-scene/src/cars.rs` | helper import of render/pc/engine only |
| 23 | `catalog.test.ts` | 3 | port | W0-015, W0-115, W0-015, W0-115 | `client/base/src/content_index.rs, client/logic/src/buy_catalog.rs` | ported in wave 0 (done); W0-M reviews |
| 24 | `chamfers.test.ts` | 2 | port | S-01 | `client-scene/src/house/` | pure geometry |
| 25 | `chosenBuilding.test.ts` | 13 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 26 | `classicWorlds.slow.test.ts` | 1 | port | G-07 | `client-worldgen/src/macro_/ and client-base wire helpers` | real-town fixture kept as a file; .slow under slow-tests feature |
| 27 | `clipBench.test.ts` | 5 | port | S-02 | `client-scene/src/{objects,object_motion}.rs` | pure |
| 28 | `closeUp.test.ts` | 3 | port | S-03 | `client-scene/src/characters/` | pure; Babylon golden JSON kept as file where present |
| 29 | `connectedStreets.slow.test.ts` | 5 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 30 | `contactShadow.test.ts` | 6 | port | W0-074, W0-074 | `client/scene/src/contact_shadow.rs` | ported in wave 0 (done); W0-M reviews |
| 31 | `containerReload.test.ts` | 2 | rewrite | R-04 | `client-render/src/assets/` | engine-bound: counterpart on the Rust loader (model copies held, CPU-copy flag) |
| 32 | `continuedPorts.slow.test.ts` | 1 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 33 | `countryBends.slow.test.ts` | 1 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 34 | `countryCorridors.slow.test.ts` | 2 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 35 | `countryRoads.test.ts` | 5 | port | S-05 | `client-scene/src/roads/` | pure |
| 36 | `doors.test.ts` | 8 | port | W0-054, W0-054 | `client/scene/src/doors.rs` | ported in wave 0 (done); W0-M reviews |
| 37 | `driveways.slow.test.ts` | 2 | port | G-05 | `client-worldgen/src/{flats,garden_fences,town_rides,housegen}.rs` | pure; .slow under slow-tests feature |
| 38 | `easedBox.test.ts` | 2 | port | W0-051, W0-051 | `client/scene/src/geometry.rs` | ported in wave 0 (done); W0-M reviews |
| 39 | `editBuildup.test.ts` | 14 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 40 | `editBuildup.slow.test.ts` | 1 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 41 | `editLots.test.ts` | 12 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 42 | `editSettle.slow.test.ts` | 8 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 43 | `editStreets.test.ts` | 48 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 44 | `editVillages.slow.test.ts` | 13 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 45 | `events.test.ts` | 12 | port | W0-015, W0-089, W0-015, W0-089 | `client/base/src/content_index.rs, client/media/src/audio_events.rs` | ported in wave 0 (done); W0-M reviews |
| 46 | `faces.test.ts` | 8 | port | W0-083 | `client/scene/src/char_layout.rs` | ported in wave 0 (done); W0-M reviews |
| 47 | `farmland.test.ts` | 11 | port | W0-081, W0-081 | `client/scene/src/farmland.rs` | ported in wave 0 (done); W0-M reviews |
| 48 | `farNear.test.ts` | 8 | port | S-01 | `client-scene/src/house/` | pure geometry |
| 49 | `fencePosts.test.ts` | 2 | port | S-06 | `client-scene/src/street/` | pure |
| 50 | `fenceWalls.test.ts` | 4 | port | S-06 | `client-scene/src/street/` | pure |
| 51 | `finishes.test.ts` | 9 | rewrite | H-04 | `client-render/ (finish layers)` | engine-bound: finish table and its shader inputs |
| 52 | `flatHome.test.ts` | 4 | port | W0-110, W0-110 | `client/logic/src/flat_build.rs` | ported in wave 0 (done); W0-M reviews |
| 53 | `flatLids.test.ts` | 7 | port | W0-082, W0-082 | `client/scene/src/flat_lids.rs` | ported in wave 0 (done); W0-M reviews |
| 54 | `flats.test.ts` | 9 | port | G-05 | `client-worldgen/src/{flats,garden_fences,town_rides,housegen}.rs` | pure; .slow under slow-tests feature |
| 55 | `floorings.test.ts` | 6 | port | W0-047, W0-047 | `client/worldgen/src/floorings.rs` | ported in wave 0 (done); W0-M reviews |
| 56 | `footsteps.test.ts` | 6 | port | W0-094, W0-094 | `client/media/src/footstep_rules.rs` | ported in wave 0 (done); W0-M reviews |
| 57 | `gait.test.ts` | 2 | port | S-03 | `client-scene/src/characters/` | pure; Babylon golden JSON kept as file where present |
| 58 | `garage.test.ts` | 6 | port | W0-045 | `client/worldgen/src/garage.rs` | ported in wave 0 (done); W0-M reviews |
| 59 | `gardenFences.slow.test.ts` | 5 | port | G-05 | `client-worldgen/src/{flats,garden_fences,town_rides,housegen}.rs` | pure; .slow under slow-tests feature |
| 60 | `gateSwing.test.ts` | 2 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 61 | `geoMerge.test.ts` | 7 | port | W0-051, W0-051 | `client/scene/src/geometry.rs` | ported in wave 0 (done); W0-M reviews |
| 62 | `gltfAccessors.test.ts` | 2 | port | W0-052 | `client/scene/src/gltf_accessors.rs` | ported in wave 0 (done); W0-M reviews |
| 63 | `grass.test.ts` | 12 | port | S-07 | `client-scene/src/nature/` | pure; .slow ones under the slow-tests feature |
| 64 | `grassUpload.test.ts` | 3 | rewrite | R-14 | `client-render/src/grass.rs` | engine-bound: grass upload rows |
| 65 | `groundShade.test.ts` | 6 | port | W0-077, W0-077 | `client/scene/src/ground_shade.rs` | ported in wave 0 (done); W0-M reviews |
| 66 | `gutters.test.ts` | 7 | port | S-01 | `client-scene/src/house/` | pure geometry |
| 67 | `heldFrames.test.ts` | 4 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 68 | `homes.test.ts` | 4 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 69 | `houseCar.test.ts` | 3 | port | S-08 | `client-scene/src/cars.rs` | pure |
| 70 | `householdBeds.test.ts` | 4 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 71 | `householdOffer.test.ts` | 5 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 72 | `imageProcessing.test.ts` | 4 | port | W0-060 | `client/scene/src/image_processing.rs` | ported in wave 0 (done); W0-M reviews |
| 73 | `inferenceSchedule.test.ts` | 6 | rewrite | ML-04 | `client-ml/src/schedule.rs` | ORT-free schedule; Svelte store removed |
| 74 | `instancesBox.test.ts` | 2 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 75 | `isolationWorker.test.ts` | 4 | rewrite | A-08 | `client-sw/src/lib.rs` | done (A-08, SW-CRATE): its 5 cases are `client-sw`'s tests against the Rust rules, plus a check that the hand-written matchers are the JS file's patterns; the TS test stays for `isolation-sw.js` until the switch |
| 76 | `junctions.test.ts` | 17 | port | W0-040, W0-040 | `client/worldgen/src/junctions.rs` | ported in wave 0 (done); W0-M reviews |
| 77 | `keys.test.ts` | 8 | port | W0-107 | `client/logic/src/keys.rs` | ported in wave 0 (done); W0-M reviews |
| 78 | `lampChanges.test.ts` | 3 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 79 | `lampShadows.test.ts` | 4 | port | W0-055 | `client/scene/src/lamp_shadows.rs` | ported in wave 0 (done); W0-M reviews |
| 80 | `land.test.ts` | 12 | port | W0-032, W0-032 | `client/worldgen/src/land.rs` | ported in wave 0 (done); W0-M reviews |
| 81 | `landBake.test.ts` | 26 | port | W0-079, W0-079 | `client/scene/src/land_bake.rs` | ported in wave 0 (done); W0-M reviews |
| 82 | `landBridges.test.ts` | 2 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 83 | `landBrush.test.ts` | 34 | port | W0-033, W0-033 | `client/worldgen/src/land_brush.rs` | ported in wave 0 (done); W0-M reviews |
| 84 | `landFirst.slow.test.ts` | 7 | port | G-03 | `client-worldgen/src/{built_surface,land_edit,land_follow}.rs` | pure; .slow under slow-tests feature |
| 85 | `landFollow.slow.test.ts` | 3 | port | G-03 | `client-worldgen/src/{built_surface,land_edit,land_follow}.rs` | pure; .slow under slow-tests feature |
| 86 | `landMode.test.ts` | 11 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 87 | `landPieces.test.ts` | 4 | port | W0-039, W0-039 | `client/worldgen/src/land_pieces.rs` | ported in wave 0 (done); W0-M reviews |
| 88 | `landPlan.test.ts` | 4 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 89 | `landRelief.test.ts` | 12 | port | S-07 | `client-scene/src/nature/` | pure; .slow ones under the slow-tests feature |
| 90 | `landSurface.test.ts` | 11 | port | S-05 | `client-scene/src/roads/` | helper import of render/pc/engine only |
| 91 | `landTools.test.ts` | 13 | port | W0-033, W0-116, W0-033, W0-116 | `client/logic/src/land_tools.rs, client/worldgen/src/land_brush.rs` | ported in wave 0 (done); W0-M reviews |
| 92 | `landVeil.test.ts` | 13 | rewrite | R-13 | `client-render/src/ground/` | engine-bound: tile LODs / veil sink (fog part: H-01) |
| 93 | `lawn.test.ts` | 6 | port | W0-078, W0-078 | `client/scene/src/lawn.rs` | ported in wave 0 (done); W0-M reviews |
| 94 | `lazyWorker.test.ts` | 11 | port | A-04 | `client-web/src/jobs.rs` | named in A-04 acceptance |
| 95 | `lightPoles.test.ts` | 1 | port | S-06 | `client-scene/src/street/` | pure |
| 96 | `llmCpuGraph.test.ts` | 2 | drop | - | - | tests the ONNX Runtime CPU graph; ORT is removed (ML-02/03 use hand-written layers) |
| 97 | `llmPositions.test.ts` | 3 | port | W0-101, W0-101 | `client/media/src/llm_sample.rs` | ported in wave 0 (done); W0-M reviews |
| 98 | `llmRestart.test.ts` | 1 | rewrite | ML-04 | `client-ml/src/schedule.rs` | ORT-free schedule; Svelte store removed |
| 99 | `markings.test.ts` | 9 | port | S-05 | `client-scene/src/roads/` | pure |
| 100 | `math.test.ts` | 9 | port | W0-050 | `client/scene/src/math.rs` | ported in wave 0 (done); W0-M reviews |
| 101 | `menuStill.test.ts` | 2 | port | G-14 | `client-game/src/menu.rs` | Cache API part is A-06; the rule is pure |
| 102 | `meshCpuCopy.test.ts` | 5 | rewrite | R-04 | `client-render/src/assets/` | engine-bound: counterpart on the Rust loader (model copies held, CPU-copy flag) |
| 103 | `mirrorsDue.test.ts` | 2 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 104 | `modelFiles.test.ts` | 6 | port | R-04 | `client-scene/src/model_files.rs` | named in R-04 acceptance |
| 105 | `modelParts.test.ts` | 7 | port | W0-072, W0-073, W0-072, W0-073 | `client/scene/src/model_parts_a.rs, client/scene/src/model_parts_b.rs` | ported in wave 0 (done); W0-M reviews |
| 106 | `motorway.test.ts` | 11 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 107 | `motorway.slow.test.ts` | 1 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 108 | `motorwayFit.slow.test.ts` | 1 | port | G-04 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | A* heap tie order must match; .slow under slow-tests feature |
| 109 | `moveIn.test.ts` | 9 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 110 | `music.test.ts` | 1 | port | W0-088, W0-088 | `client/media/src/audio_catalog.rs` | ported in wave 0 (done); W0-M reviews |
| 111 | `neighbourGlass.test.ts` | 1 | port | S-06 | `client-scene/src/street/` | helper import of render/pc/engine only |
| 112 | `newGameFlow.test.ts` | 16 | port | W0-042, W0-042 | `client/worldgen/src/edit_history.rs` | ported in wave 0 (done); W0-M reviews |
| 113 | `newGameReport.test.ts` | 6 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 114 | `objectMotion.test.ts` | 4 | port | S-02 | `client-scene/src/{objects,object_motion}.rs` | pure |
| 115 | `oneway.test.ts` | 12 | port | W0-037, W0-037 | `client/worldgen/src/oneway.rs` | ported in wave 0 (done); W0-M reviews |
| 116 | `oneway.slow.test.ts` | 2 | port | G-02 | `client-worldgen/src/{places,place_lots,parking,world}.rs` | pure; .slow under slow-tests feature |
| 117 | `openLots.test.ts` | 11 | port | W0-109, W0-109 | `client/logic/src/open_lots.rs` | ported in wave 0 (done); W0-M reviews |
| 118 | `outside.test.ts` | 4 | port | W0-093, W0-093 | `client/media/src/outside_rules.rs` | ported in wave 0 (done); W0-M reviews |
| 119 | `overhang.test.ts` | 4 | port | W0-046, W0-046 | `client/worldgen/src/surfaces.rs` | ported in wave 0 (done); W0-M reviews |
| 120 | `overpass.test.ts` | 20 | port | W0-028, W0-028 | `client/worldgen/src/roads_index.rs` | ported in wave 0 (done); W0-M reviews |
| 121 | `overviewCamera.test.ts` | 19 | port | W0-067, W0-067 | `client/scene/src/overview_camera.rs` | ported in wave 0 (done); W0-M reviews |
| 122 | `parkedBike.test.ts` | 4 | port | W0-075 | `client/scene/src/parked.rs` | ported in wave 0 (done); W0-M reviews |
| 123 | `parkingRules.test.ts` | 2 | port | G-02 | `client-worldgen/src/{places,place_lots,parking,world}.rs` | pure; .slow under slow-tests feature |
| 124 | `paving.test.ts` | 17 | port | W0-047, W0-047 | `client/worldgen/src/floorings.rs` | ported in wave 0 (done); W0-M reviews |
| 125 | `placeLots.test.ts` | 6 | port | G-02 | `client-worldgen/src/{places,place_lots,parking,world}.rs` | pure; .slow under slow-tests feature |
| 126 | `placeLots.slow.test.ts` | 1 | port | G-02 | `client-worldgen/src/{places,place_lots,parking,world}.rs` | pure; .slow under slow-tests feature |
| 127 | `pmath.test.ts` | 2 | port | W0-001 | `client/base/src/pmath.rs` | ported in wave 0 (done); W0-M reviews |
| 128 | `porch.test.ts` | 9 | port | S-01 | `client-scene/src/house/` | pure geometry |
| 129 | `porchTool.test.ts` | 5 | port | W0-044, W0-044 | `client/worldgen/src/porch.rs` | ported in wave 0 (done); W0-M reviews |
| 130 | `portraitQueue.test.ts` | 3 | rewrite | R-20 | `client-render/src/preview/` | engine-bound (types only today): queue rule written against the one device |
| 131 | `price.test.ts` | 7 | port | G-06 | `client-worldgen/src/{price,people}.rs` | pure |
| 132 | `profileOf.test.ts` | 6 | port | G-03 | `client-worldgen/src/{built_surface,land_edit,land_follow}.rs` | pure; .slow under slow-tests feature |
| 133 | `pullOverStreets.test.ts` | 1 | port | S-06 | `client-scene/src/street/` | pure |
| 134 | `realTown.test.ts` | 2 | port | G-07 | `client-worldgen/src/macro_/ and client-base wire helpers` | real-town fixture kept as a file; .slow under slow-tests feature |
| 135 | `relaidTown.slow.test.ts` | 1 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 136 | `renderData.slow.test.ts` | 2 | port | S-07 | `client-scene/src/nature/` | pure; .slow ones under the slow-tests feature |
| 137 | `residentProps.test.ts` | 1 | rewrite | R-06 | `client-render/src/residents.rs` | engine-bound: props on the resident rows |
| 138 | `residents.test.ts` | 4 | port | S-04 | `client-scene/src/characters/residents.rs` | snapshot golden (.snap) becomes a JSON file or insta; Babylon fixture kept; cost rules: no allocation per frame |
| 139 | `residentsCost.test.ts` | 9 | port | S-04 | `client-scene/src/characters/residents.rs` | snapshot golden (.snap) becomes a JSON file or insta; Babylon fixture kept; cost rules: no allocation per frame |
| 140 | `residentsGround.test.ts` | 3 | port | S-04 | `client-scene/src/characters/residents.rs` | snapshot golden (.snap) becomes a JSON file or insta; Babylon fixture kept; cost rules: no allocation per frame |
| 141 | `resolution.test.ts` | 4 | port | W0-021 | `client/base/src/resolution.rs` | ported in wave 0 (done); W0-M reviews |
| 142 | `riderReveal.test.ts` | 5 | port | W0-085 | `client/scene/src/char_vehicles.rs` | ported in wave 0 (done); W0-M reviews |
| 143 | `rightHand.test.ts` | 4 | rewrite | R-18 | `client-render/src/{movers,overview}.rs` | engine-bound: rewritten against the renderer's CPU rule |
| 144 | `roadHierarchy.test.ts` | 4 | port | S-05 | `client-scene/src/roads/` | pure |
| 145 | `roadHierarchySurface.test.ts` | 10 | port | G-03 | `client-worldgen/src/{built_surface,land_edit,land_follow}.rs` | pure; .slow under slow-tests feature |
| 146 | `roadKinds.test.ts` | 3 | port | W0-009, W0-009 | `client/base/src/road_kinds.rs` | ported in wave 0 (done); W0-M reviews |
| 147 | `roads.test.ts` | 8 | port | W0-026, W0-027, W0-028, W0-029, W0-026, W0-027, W0-028, W0-029 | `client/worldgen/src/roads_basics.rs, client/worldgen/src/roads_index.rs, client/worldgen/src/roads_query.rs, client/worldgen/src/roads_shapes.rs` | ported in wave 0 (done); W0-M reviews |
| 148 | `roam.test.ts` | 11 | port | W0-024, W0-064, W0-065, W0-024, W0-065 | `client/base/src/chunks.rs, client/scene/src/focus.rs, client/scene/src/orbit.rs` | ported in wave 0 (done); W0-M reviews |
| 149 | `roofArea.test.ts` | 6 | port | S-01 | `client-scene/src/house/` | pure geometry |
| 150 | `roofShapes.test.ts` | 9 | port | S-01 | `client-scene/src/house/` | pure geometry |
| 151 | `roomLight.test.ts` | 5 | port | W0-059, W0-059 | `client/scene/src/room_light.rs` | ported in wave 0 (done); W0-M reviews |
| 152 | `sameContent.test.ts` | 3 | port | G-09 | `client-worldgen identity caches / client-game/src/jobs.rs` | generation ids replace identity compare: rewrite the cases to the id rule |
| 153 | `sampleWorlds.slow.test.ts` | 2 | rewrite | T-03 | `crates/tools/src/bin/` | runs tools/worlds/sample.ts today: becomes the cargo bin and its check |
| 154 | `saves.test.ts` | 8 | port | W0-023, W0-023 | `client/base/src/saves_rules.rs` | ported in wave 0 (done); W0-M reviews |
| 155 | `seededPeople.test.ts` | 13 | port | G-06 | `client-worldgen/src/{price,people}.rs` | pure |
| 156 | `shadowSquare.test.ts` | 10 | rewrite | S-11 | `client-render/src/policy/` | engine-bound: the rule moves to a CPU policy, the test drives it without an engine |
| 157 | `shapeLandMeta.test.ts` | 5 | port | W0-007, W0-007 | `client/base/src/protocol_command.rs` | ported in wave 0 (done); W0-M reviews |
| 158 | `sharpestTurn.test.ts` | 5 | port | W0-027, W0-027 | `client/worldgen/src/roads_query.rs` | ported in wave 0 (done); W0-M reviews |
| 159 | `shutDoors.test.ts` | 4 | port | W0-054, W0-054 | `client/scene/src/doors.rs` | ported in wave 0 (done); W0-M reviews |
| 160 | `signalHeads.test.ts` | 1 | rewrite | R-18 | `client-render/src/{movers,overview}.rs` | engine-bound: rewritten against the renderer's CPU rule |
| 161 | `signals.test.ts` | 13 | port | S-06 | `client-scene/src/street/` | helper import of render/pc/engine only |
| 162 | `skyMap.test.ts` | 3 | port | W0-061, W0-061 | `client/scene/src/sky_map.rs` | ported in wave 0 (done); W0-M reviews |
| 163 | `snapshotLayout.ts` | 0 | drop | - | - | support file, not a test: the client reads sim-core's layout constants |
| 164 | `sounds.test.ts` | 6 | port | W0-087, W0-088, W0-091, W0-088 | `client/media/src/audio_catalog.rs, client/media/src/audio_kinds.rs, client/media/src/loudness.rs` | ported in wave 0 (done); W0-M reviews |
| 165 | `space.test.ts` | 9 | port | W0-090, W0-092, W0-090, W0-092 | `client/media/src/acoustics.rs, client/media/src/offline.rs` | ported in wave 0 (done); W0-M reviews |
| 166 | `speed.test.ts` | 13 | port | W0-104 | `client/logic/src/speed.rs` | ported in wave 0 (done); W0-M reviews |
| 167 | `staffUniform.test.ts` | 3 | port | W0-015, W0-015 | `client/base/src/content_index.rs` | ported in wave 0 (done); W0-M reviews |
| 168 | `streamOrder.test.ts` | 2 | port | A-05 | `client-web/src/{fetch,stream}.rs` | named in A-05 acceptance |
| 169 | `streamPlan.test.ts` | 3 | port | W0-111, W0-111 | `client/logic/src/stream_plan.rs` | ported in wave 0 (done); W0-M reviews |
| 170 | `streetChunks.test.ts` | 20 | port | S-06 | `client-scene/src/street/` | pure |
| 171 | `streetFacing.test.ts` | 1 | port | S-06 | `client-scene/src/street/` | pure |
| 172 | `streetTool.test.ts` | 31 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 173 | `streetTool.slow.test.ts` | 1 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 174 | `sunTurned.test.ts` | 1 | port | W0-058, W0-058 | `client/scene/src/environment.rs` | ported in wave 0 (done); W0-M reviews |
| 175 | `sway.test.ts` | 5 | port | W0-084 | `client/scene/src/char_sway.rs` | ported in wave 0 (done); W0-M reviews |
| 176 | `tagLayout.test.ts` | 6 | port | W0-106 | `client/logic/src/tag_layout.rs` | ported in wave 0 (done); W0-M reviews |
| 177 | `talkClean.test.ts` | 3 | port | W0-102 | `client/media/src/talk_clean.rs` | ported in wave 0 (done); W0-M reviews |
| 178 | `terrainTiles.test.ts` | 7 | rewrite | R-13 | `client-render/src/ground/` | engine-bound: tile LODs / veil sink (fog part: H-01) |
| 179 | `tickRates.test.ts` | 6 | port | W0-010, W0-025, W0-104, W0-025 | `client/base/src/lens.rs, client/base/src/snapshot_layout.rs, client/logic/src/speed.rs` | ported in wave 0 (done); W0-M reviews |
| 180 | `townBuildings.test.ts` | 9 | port | S-06 | `client-scene/src/street/` | pure |
| 181 | `townCamera.test.ts` | 30 | port | W0-025, W0-064, W0-066, W0-025, W0-066 | `client/base/src/lens.rs, client/scene/src/orbit.rs, client/scene/src/town_camera.rs` | ported in wave 0 (done); W0-M reviews |
| 182 | `townEditor.test.ts` | 23 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 183 | `townEditor.slow.test.ts` | 1 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
| 184 | `townJobs.slow.test.ts` | 3 | port | G-09 | `client-worldgen identity caches / client-game/src/jobs.rs` | generation ids replace identity compare: rewrite the cases to the id rule |
| 185 | `townMap.test.ts` | 19 | port | W0-113, W0-114, W0-113, W0-114 | `client/logic/src/map_view.rs, client/logic/src/place.rs` | ported in wave 0 (done); W0-M reviews |
| 186 | `townRides.slow.test.ts` | 2 | port | G-05 | `client-worldgen/src/{flats,garden_fences,town_rides,housegen}.rs` | pure; .slow under slow-tests feature |
| 187 | `townTags.test.ts` | 32 | port | W0-106, W0-118, W0-118 | `client/logic/src/tag_layout.rs, client/logic/src/town_small.rs` | ported in wave 0 (done); W0-M reviews |
| 188 | `treeCrowns.slow.test.ts` | 3 | port | S-07 | `client-scene/src/nature/` | pure; .slow ones under the slow-tests feature |
| 189 | `tune.test.ts` | 6 | port | W0-056 | `client/scene/src/tune.rs` | ported in wave 0 (done); W0-M reviews |
| 190 | `uiUpdates.test.ts` | 1 | port | W0-105, W0-105 | `client/logic/src/ui_updates.rs` | ported in wave 0 (done); W0-M reviews |
| 191 | `useBrush.test.ts` | 4 | port | G-08 | `client-worldgen/src/edit/` | pure; .slow under slow-tests feature |
| 192 | `useOverlay.test.ts` | 5 | rewrite | R-18 | `client-render/src/{movers,overview}.rs` | engine-bound: rewritten against the renderer's CPU rule |
| 193 | `uses.test.ts` | 7 | port | W0-041, W0-041 | `client/worldgen/src/uses.rs` | ported in wave 0 (done); W0-M reviews |
| 194 | `voiceBusyShare.test.ts` | 2 | port | W0-097 | `client/media/src/busy_share.rs` | ported in wave 0 (done); W0-M reviews |
| 195 | `walk.test.ts` | 3 | port | W0-108, W0-108 | `client/logic/src/walk_rules.rs` | ported in wave 0 (done); W0-M reviews |
| 196 | `wallCut.test.ts` | 5 | rewrite | S-01 | `client-scene/src/house/ + H-03 cutaway` | engine-bound: geometry half ported to S-01, cutaway shader half checked by H-03 |
| 197 | `waterFlow.test.ts` | 8 | port | W0-080, W0-080 | `client/scene/src/water_flow.rs` | ported in wave 0 (done); W0-M reviews |
| 198 | `wealth.test.ts` | 4 | port | W0-043, W0-043 | `client/worldgen/src/wealth.rs` | ported in wave 0 (done); W0-M reviews |
| 199 | `windowPools.test.ts` | 5 | port | S-06 | `client-scene/src/street/` | pure |
| 200 | `workerProtocol.test.ts` | 10 | port | W0-010 | `client/base/src/snapshot_layout.rs` | ported in wave 0 (done); W0-M reviews |
| 201 | `worldCode.test.ts` | 7 | port | W0-049, W0-049 | `client/worldgen/src/world_code.rs` | ported in wave 0 (done); W0-M reviews |
| 202 | `worldOptionChoices.test.ts` | 7 | port | W0-048, W0-048 | `client/worldgen/src/world_options.rs` | ported in wave 0 (done); W0-M reviews |
| 203 | `worldOptions.slow.test.ts` | 6 | port | G-02 | `client-worldgen/src/{places,place_lots,parking,world}.rs` | pure; .slow under slow-tests feature |
| 204 | `worldSoundOf.test.ts` | 5 | port | W0-095, W0-095 | `client/media/src/world_sound_of.rs` | ported in wave 0 (done); W0-M reviews |
| 205 | `zones.test.ts` | 6 | port | W0-076, W0-076 | `client/scene/src/zones.rs` | ported in wave 0 (done); W0-M reviews |
| 206 | `zoneTool.test.ts` | 9 | port | G-13 | `client-game/src/editor/, client-logic/src/` | pure editor/flow logic; Svelte imports (ui/state.svelte, ui/app.svelte) replaced by the Rust state |
