// Goldens for G-03 (built_surface.rs, land_edit.rs, land_follow.rs), from the TS:
// `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g03.ts` writes surface.json (and the others) here.
import { writeFileSync } from 'node:fs';

const OUT = new URL('.', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });

const L = await import('../../../../web/src/game/land.ts');
const B = await import('../../../../web/src/render/shared/builtSurface.ts');
const { chunkAt } = await import('../../../../web/src/render/shared/chunks.ts');
type RoadPlan = import('../../../../web/src/core/protocol.ts').RoadPlan;
type Land = import('../../../../web/src/game/land.ts').Land;

/** Numbers as they are, the non-finite ones as strings; typed arrays as arrays. */
const replacer = (_k: string, v: unknown) => {
  if (typeof v === 'number' && !Number.isFinite(v)) return String(v);
  if (ArrayBuffer.isView(v)) return Array.from(v as unknown as ArrayLike<number>, (x) => (Number.isFinite(x) ? x : String(x)));
  return v;
};
const write = (file: string, v: unknown) => writeFileSync(`${OUT}${file}`, JSON.stringify(v, replacer));

// (Copies: the land and the surface's arrays change in place after.)
const landOf = (l: Land) => ({ cols: l.cols, rows: l.rows, h: l.h.slice(), wl: l.wl.slice() });

/** A road from `a` to `b`, a point a metre (builtSurface.test.ts `line`). */
function line(a: [number, number], b: [number, number], width: number, kind: RoadPlan['kind'], ends: RoadPlan['ends'], extra: Partial<RoadPlan> = {}): RoadPlan {
  const n = Math.max(1, Math.round(Math.hypot(b[0] - a[0], b[1] - a[1])));
  const points = Array.from({ length: n + 1 }, (_, k): [number, number] => [a[0] + ((b[0] - a[0]) * k) / n, a[1] + ((b[1] - a[1]) * k) / n]);
  return { points, width, kind, ends, ...extra };
}

/** Everything a surface answers, to the bit. */
function dump(s: InstanceType<typeof B.BuiltSurface>, probes: [number, number][]) {
  return {
    conformed: s.conformed.slice(),
    graded: s.graded(),
    profiles: s.roads.map((_, i) => ({ s: s.profile(i).s.slice(), y: s.profile(i).y.slice() })),
    pads: s.plots.map((_, i) => s.padY(i)),
    entries: s.plots.map((_, i) => s.entryY(i)),
    junctions: s.junctionHeights,
    overpasses: s.overpasses,
    roadsSig: s.roadsSig(),
    chunkSigs: [0, 64, 128].flatMap((x) => [0, 64].map((z) => s.chunkSig(chunkAt(x, z)))),
    probes: probes.map(([x, z]) => [s.at(x, z), s.landAt(x, z), s.groundUnder(x, z), s.padAt(x, z), s.roadAt(x, z)]),
  };
}
const probesOf = (W: number, D: number) => Array.from({ length: 60 }, (_, k): [number, number] => [((k * 37.3) % W) + 0.25, ((k * 23.9) % D) + 0.5]);

// ---- the test world (builtSurface.test.ts) ----
const [W, D] = [160, 120];
function makeLand(): Land {
  const land = L.blankLand(W, D, 'follow');
  for (let j = 0; j < land.rows; j++) {
    for (let i = 0; i < land.cols; i++) {
      const [x, z] = [i * L.LAND_CELL, j * L.LAND_CELL];
      const k = j * land.cols + i;
      if (x >= 70 && x <= 84) {
        land.wl[k] = 0;
        land.h[k] = -150;
      } else land.h[k] = Math.round((10 * Math.sin(x / 25) + 0.15 * z + 2 * Math.sin(z / 7)) * 100);
    }
  }
  return land;
}
const roads: RoadPlan[] = [
  line([0, 40], [130, 40], 7, 'street', ['out', 'join'], { bridge: [66, 88] }),
  line([30, 42.15], [30, 110], 7, 'lane', ['join', 'dead']),
  line([130, 40], [159, 40], 7, 'country', ['join', 'out']),
  line([110, 43.5], [110, 100], 2, 'trail', ['join', 'dead']),
  line([55, 5], [55, 75], 7, 'street', ['dead', 'dead']),
];
const plots = [
  { x: 10, z: 20, w: 15, d: 15 },
  { x: 34, z: 60, w: 15, d: 15 },
  { x: 130, z: 90, w: 10, d: 10 },
];
const world = { plots, meta: { roads, paths: [{ x: 20, z: 35, w: 3, d: 1.5 }, { x: 33.5, z: 66, w: 0.5, d: 1 }], facing: [2, 1, 0], world: { landscape: { slope: 0.4 } } } };
const out: Record<string, unknown> = {};
{
  const land = makeLand();
  const s = B.builtSurfaceOf(world, land);
  out.test = { land: landOf(land), world, surfacePlots: B.surfacePlots(world), ...dump(s, probesOf(W, D)) };
  // An edit, then `update`.
  const rect = { i0: 10, j0: 25, i1: 30, j1: 45 };
  for (let j = rect.j0; j < rect.j1; j++) for (let i = rect.i0; i < rect.i1; i++) land.h[j * land.cols + i] += 400;
  const change = s.update(rect);
  out.update = { change, versions: [chunkAt(30, 80), chunkAt(0, 0), chunkAt(64, 0)].map((c) => s.version(c)), moves: s.moves, ...dump(s, probesOf(W, D)) };
  // A hill under the street, settled.
  const hilly = makeLand();
  const t = B.builtSurfaceOf(world, hilly);
  const hill = { i0: 5, j0: 12, i1: 20, j1: 24 };
  for (let j = hill.j0; j < hill.j1; j++) for (let i = hill.i0; i < hill.i1; i++) hilly.h[j * hilly.cols + i] += 1200;
  const settled = t.settleCuts(hill);
  out.settle = { settled, h: hilly.h.slice(), ...dump(t, probesOf(W, D)) };
}

// ---- the small cases (builtSurface.test.ts) ----
{
  const slope = L.blankLand(120, 60, 'follow');
  for (let j = 0; j < slope.rows; j++) for (let i = 0; i < slope.cols; i++) slope.h[j * slope.cols + i] = Math.round(0.08 * i * L.LAND_CELL * 100);
  const street = [line([0, 20], [119, 20], 7, 'street', ['out', 'out'])];
  const lots = [
    { x: 20, z: 0, w: 20, d: 16, entry: { road: 0, s: 30 }, front: [20, 40] as [number, number] },
    { x: 40, z: 0, w: 20, d: 16, entry: { road: 0, s: 50 }, front: [40, 60] as [number, number] },
  ];
  const both = new B.BuiltSurface(slope, street, lots, [], 0.4);
  out.steepStreet = { land: landOf(slope), roads: street, lots, ...dump(both, probesOf(120, 60)) };
  const gentle = L.blankLand(120, 60, 'follow');
  for (let j = 0; j < gentle.rows; j++) for (let i = 0; i < gentle.cols; i++) gentle.h[j * gentle.cols + i] = Math.round(0.04 * i * L.LAND_CELL * 100);
  const three = [
    { x: 10, z: 10, w: 15, d: 15, entry: null },
    { x: 25, z: 10, w: 15, d: 15, entry: null },
    { x: 80, z: 10, w: 15, d: 15, entry: null },
  ];
  out.touching = { land: landOf(gentle), lots: three, ...dump(new B.BuiltSurface(gentle, [], three, [], 0.4), probesOf(120, 60)) };
}
{
  const land = L.blankLand(W, D, 'follow');
  for (let j = 0; j < land.rows; j++) {
    for (let i = 0; i < land.cols; i++) {
      const x = i * L.LAND_CELL;
      const k = j * land.cols + i;
      if (x >= 58 && x <= 72) [land.h[k], land.wl[k]] = [-150, 0];
      else land.h[k] = x < 40 ? 400 : 40;
    }
  }
  const deckWorld = { plots: [], meta: { roads: [line([0, 60], [140, 60], 7, 'country', ['out', 'out'], { bridge: [46, 74] })], world: { landscape: { slope: 0.4 } } } };
  out.deck = { land: landOf(land), world: deckWorld, ...dump(B.builtSurfaceOf(deckWorld, land), probesOf(W, D)) };
}
{
  const gentle = L.blankLand(60, 60, 'follow');
  for (let j = 0; j < gentle.rows; j++) for (let i = 0; i < gentle.cols; i++) gentle.h[j * gentle.cols + i] = Math.round((0.01 * i + 0.02 * j) * L.LAND_CELL * 100);
  const steep = L.blankLand(60, 60, 'follow');
  for (let j = 0; j < steep.rows; j++) for (let i = 0; i < steep.cols; i++) steep.h[j * steep.cols + i] = Math.round(0.1 * j * L.LAND_CELL * 100);
  const lot = { x: 11, z: 17, w: 9, d: 19, entry: null };
  out.offGrain = [gentle, steep].map((l) => ({ land: landOf(l), lots: [lot], ...dump(new B.BuiltSurface(l, [], [lot], [], 0.75), probesOf(60, 60)) }));
}

// ---- a world with all the rest: a motorway's two carriageways, an overpass over them, a ramp merging, two towns too far
// apart in height for the country road between them, a bridge, a ring, a trail, the sim's junctions ----
{
  const [MW, MD] = [400, 320];
  const land = L.blankLand(MW, MD, 'follow');
  for (let j = 0; j < land.rows; j++) {
    for (let i = 0; i < land.cols; i++) {
      const [x, z] = [i * L.LAND_CELL, j * L.LAND_CELL];
      const k = j * land.cols + i;
      if (z >= 200 && z <= 212 && x > 150) {
        land.wl[k] = 50;
        land.h[k] = -100;
        continue;
      }
      const village = 32 * Math.exp(-(((x - 70) / 60) ** 2 + ((z - 285) / 35) ** 2));
      land.h[k] = Math.round((8 * Math.sin(x / 40) + 0.05 * z + 3 * Math.sin(z / 13) + village) * 100);
    }
  }
  const ring = Array.from({ length: 33 }, (_, k): [number, number] => {
    const a = (k / 32) * 2 * Math.PI;
    return [Math.round((330 + 15 * Math.cos(a)) * 100) / 100, Math.round((150 + 15 * Math.sin(a)) * 100) / 100];
  });
  ring[32] = ring[0];
  const big: RoadPlan[] = [
    // 0, 1: the motorway's carriageways.
    line([0, 60], [399, 60], 9, 'motorway', ['out', 'out']),
    line([399, 72], [0, 72], 9, 'motorway', ['out', 'out']),
    // 2: a street over them.
    line([200, 0], [200, 130], 7, 'street', ['out', 'join'], { raised: [[45, 90]], crosses: [{ road: 0, s: 60 }, { road: 1, s: 72 }] }),
    // 3: the town's street, 4: a lane off it, 5: the ramp onto the motorway.
    line([100, 130], [300, 130], 7, 'street', ['join', 'join']),
    line([250, 133.5], [250, 190], 6, 'lane', ['join', 'dead']),
    line([120, 100], [170, 72], 5, 'ramp', ['dead', 'merge']),
    // 6: a country road out over the river; 7: one up to the village; 8: the village's street.
    line([300, 130], [360, 260], 7, 'country', ['join', 'out'], { bridge: [75, 95] }),
    line([100, 130], [70, 280], 7, 'country', ['join', 'join']),
    line([20, 280], [120, 280], 7, 'street', ['dead', 'dead']),
    // 9: a ring; 10: a trail.
    { points: ring, width: 6, kind: 'street', ends: ['loop', 'loop'] },
    line([250, 190], [230, 240], 2, 'trail', ['join', 'dead']),
  ];
  const lots = [];
  const paths = [];
  const facing = [];
  for (let k = 0; k < 6; k++) {
    const x = 110 + k * 24;
    if (x > 185 && x < 215) continue;
    lots.push({ x, z: 110, w: 20, d: 16 });
    paths.push({ x: x + 9, z: 126, w: 2, d: 0.5 });
    facing.push(2);
  }
  lots.push({ x: 40, z: 284, w: 18, d: 18 }, { x: 60, z: 284, w: 18, d: 18 }, { x: 254, z: 150, w: 16, d: 20 });
  facing.push(0, 0, 1);
  const arm = (road: number, dir: [number, number]) => ({ road, dir, width: 7, walkFrom: 4, walkTo: 7, stop: 7.5, light: null });
  const junctions = [
    { x: 200, z: 130, arms: [arm(2, [0, -1]), arm(3, [-1, 0]), arm(3, [1, 0])] },
    { x: 250, z: 130, arms: [arm(3, [-1, 0]), arm(3, [1, 0]), arm(4, [0, 1])] },
  ];
  const bigWorld = { plots: lots, meta: { roads: big, paths, facing, world: { landscape: { slope: 0.5 } } }, junctions };
  const s = B.builtSurfaceOf(bigWorld, land);
  out.big = { land: landOf(land), world: bigWorld, surfacePlots: B.surfacePlots(bigWorld), ...dump(s, probesOf(MW, MD)) };
  // No facing: the fronts found from the roads.
  const older = { ...bigWorld, meta: { ...bigWorld.meta, facing: undefined } };
  out.bigFronts = B.surfacePlots(older);
}

// ---- profileOf (profileOf.test.ts's land) ----
{
  const land = L.blankLand(400, 200, 'follow');
  for (let j = 0; j < land.rows; j++) {
    for (let i = 0; i < land.cols; i++) {
      const [x, z] = [i * L.LAND_CELL, j * L.LAND_CELL];
      const k = j * land.cols + i;
      if (x >= 180 && x <= 220 && j % 2 === 0) {
        land.wl[k] = 0;
        land.h[k] = -200;
        continue;
      }
      const ridge = 30 * Math.exp(-(((x - 300) / 25) ** 2));
      land.h[k] = Math.round((6 * Math.sin(x / 30) + 0.04 * x + 1.5 * Math.sin(z / 11) + ridge) * 100);
    }
  }
  const bend = (a: [number, number], b: [number, number]) => {
    const n = Math.max(1, Math.round(Math.hypot(b[0] - a[0], b[1] - a[1]) / 5));
    return Array.from({ length: n + 1 }, (_, k): [number, number] => [a[0] + ((b[0] - a[0]) * k) / n, a[1] + ((b[1] - a[1]) * k) / n + 6 * Math.sin((k / n) * Math.PI)]);
  };
  const cases: { points: [number, number][]; kind: string; ends?: { start?: number; end?: number } }[] = [];
  for (const kind of ['street', 'lane', 'country', 'trail', 'motorway']) cases.push({ points: bend([10, 100], [250, 120]), kind });
  cases.push({ points: bend([10, 100], [250, 120]), kind: 'street', ends: { start: 3.5, end: -1 } });
  cases.push({ points: bend([240, 60], [360, 60]), kind: 'street', ends: { end: 20 } });
  cases.push({ points: bend([240, 60], [360, 60]), kind: 'country' });
  cases.push({ points: bend([100, 150], [300, 150]), kind: 'country' });
  cases.push({ points: [[5, 5]], kind: 'street' });
  cases.push({ points: [[5, 5], [5, 5]], kind: 'street', ends: { start: 2 } });
  out.profiles = { land: landOf(land), cases: cases.map((c) => ({ ...c, out: B.profileOf(c.points, c.kind as never, land, c.ends) })) };
}
write('surface.json', out);

// ---- the land editor (landEdit.ts): the built land's guard, the zones, strokes and their prices, the sim's water ----
{
  const E = await import('../../../../web/src/game/landEdit.ts');
  const { fbm } = await import('../../../../web/src/game/noise.ts');
  const PRICES = { earth: 3, mountain: 0.02, water: 2, woods: 6, meadow: 1, fields: 2, clear: 1.5 };
  const road: RoadPlan = { points: Array.from({ length: 33 }, (_, k): [number, number] => [k * 8, 200]), width: 7, ends: ['out', 'out'], kind: 'country', bridge: [40, 80] };
  const built = { width: 256, depth: 256, plots: [{ x: 100, z: 100, w: 20, d: 30 }, { x: 37.5, z: 20.25, w: 11, d: 9 }], roads: [road, line([150, 0], [180, 120], 6, 'lane', ['out', 'dead'])] };
  const guard = new E.Protection(128, 128, built);
  const land = L.blankLand(256, 256);
  for (let j = 0; j < land.rows; j++) for (let i = 0; i < land.cols; i++) land.h[j * land.cols + i] = Math.round((2 + fbm(i / 20, j / 20, 7, 3) * 6) * 100);
  for (let k = 0; k < land.h.length; k++) if (land.h[k] < 300) land.wl[k] = 300;
  const start = { h: Array.from(land.h), wl: Array.from(land.wl) };
  const editor = E.LandEditor.forWorld(land, built, { water: undefined, zones: [{ kind: 'hill', poly: [[0, 0], [40, 0], [40, 40]] }] });
  const brushes: [Parameters<typeof editor.stroke>[0], [number, number][]][] = [
    [{ tool: 'raise', radius: 24, strength: 0.8 }, [[60, 60], [70, 64], [90, 80], [90, 80], [90, 80]]],
    [{ tool: 'lake', radius: 14, strength: 0.5 }, [[200, 60], [210, 70]]],
    [{ tool: 'woods', radius: 20, strength: 1 }, [[40, 160], [80, 170]]],
    [{ tool: 'river', radius: 5, strength: 0.5 }, Array.from({ length: 30 }, (_, k): [number, number] => [20 + k * 7, 240 - k * 2])],
    [{ tool: 'peak', radius: 40, strength: 1, height: 20 }, [[180, 180]]],
    [{ tool: 'flatten', radius: 2, strength: 1 }, [[30.4, 120.2], [36.9, 125.1], [50, 125]]],
  ];
  const costs: number[] = [];
  for (const [b, pts] of brushes) {
    const p = editor.stroke(b, pts);
    costs.push(p ? editor.cost(p, PRICES) : NaN);
  }
  const back = editor.undo()!;
  costs.push(editor.cost(back, PRICES));
  editor.reset();
  const resetUndone = editor.undo()!;
  costs.push(editor.cost(resetUndone, PRICES));
  write('edit.json', {
    dist: guard.dist,
    dry: guard.dry,
    dryLots: guard.dryLots,
    built,
    start,
    costs,
    after: { h: land.h.slice(), wl: land.wl.slice(), cover: land.cover.slice(), flow: land.flow!.slice() },
    water: editor.water(),
    zones: editor.zonesOf(),
    allZones: E.landZones(land),
    tiles: editor.waterTiles({ i0: 15, j0: 90, i1: 45, j1: 110 }),
    stats: editor.stats(),
  });
}
