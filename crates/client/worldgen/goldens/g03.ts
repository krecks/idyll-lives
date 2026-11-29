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

// ---- a land the town follows (landFollow.ts): a made-up place's draft on the generator's heights, its preview ----
{
  const { existsSync, readFileSync } = await import('node:fs');
  const PUBLIC = new URL('../../../../web/public', import.meta.url).pathname;
  globalThis.fetch = (async (input: string | URL | Request) => {
    const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
    const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
    return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
  }) as typeof fetch;
  const { Content } = await import('../../../../web/src/content/content.ts');
  const content = await Content.load('http://localhost/content/base.json');
  const careers = content.careerCategories;
  const F = await import('../../../../web/src/game/landFollow.ts');
  const E = await import('../../../../web/src/game/landEdit.ts');
  const M = await import('../../../../web/src/game/landMasks.ts');
  const { DEFAULT_LANDSCAPE } = await import('../../../../web/src/core/protocol.ts');
  const [W, D] = [480, 360];
  const cell = 16;
  const [gc, gr] = [Math.ceil(W / cell), Math.ceil(D / cell)];
  const h = new Float32Array(gc * gr);
  for (let r = 0; r < gr; r++) for (let c = 0; c < gc; c++) h[r * gc + c] = 20 + 12 * Math.sin(c / 4) + 0.5 * r + 25 * Math.exp(-(((c - 25) / 3) ** 2 + ((r - 18) / 3) ** 2));
  const ring = (cx: number, cz: number, R: number, n = 12): [number, number][] => Array.from({ length: n }, (_, k) => [cx + R * Math.cos((k / n) * 2 * Math.PI), cz + R * Math.sin((k / n) * 2 * Math.PI)]);
  const zones = [
    { kind: 'water', poly: ring(380, 80, 30) },
    { kind: 'water', poly: ring(100, 300, 8, 8) },
    { kind: 'water', poly: [[0, 0], [14, 0], [14, 360], [0, 360]] },
    { kind: 'woods', poly: ring(300, 40, 25, 7) },
    { kind: 'fields', poly: [[60, 200], [130, 200], [130, 260], [60, 260]] },
    { kind: 'meadow', poly: ring(220, 300, 30, 9) },
    { kind: 'hill', poly: ring(440, 40, 20, 6) },
  ];
  const mask = new Uint8Array(W * D);
  for (let z = 0; z < D; z++) for (let x = 0; x < 14; x++) mask[z * W + x] = 1;
  const roads: RoadPlan[] = [
    line([40, 120], [260, 120], 7, 'street', ['out', 'join'], { area: 0, name: 'High Street' }),
    line([150, 123.5], [150, 220], 6, 'lane', ['join', 'dead'], { area: 0 }),
    line([260, 120], [400, 300], 7, 'country', ['join', 'join']),
    line([360, 300], [460, 300], 7, 'street', ['dead', 'dead'], { area: 1 }),
    line([460, 300], [479, 250], 7, 'country', ['join', 'out']),
    line([40, 123.5], [30, 340], 7, 'country', ['join', 'dead']),
    line([150, 220], [200, 300], 2, 'trail', ['join', 'dead']),
  ];
  type Slot = Record<string, unknown>;
  const slots: Slot[] = [];
  const slot = (kind: string, area: number, x: number, z: number, w: number, d: number, facing: number, name = '') => slots.push({ index: slots.length, kind, area, template: 'cottage', name, x, z, facing, lot: 'small', w, d });
  for (let k = 0; k < 7; k++) slot(k === 1 ? 'shop' : 'house', 0, 50 + k * 24, 100, 20, 16, 2, `No. ${k + 1}`);
  for (let k = 0; k < 3; k++) slot(k === 2 ? 'shop' : 'house', 0, 154, 140 + k * 26, 16, 20, 1, k === 2 ? 'The Shop' : '');
  for (let k = 0; k < 3; k++) slot('house', 1, 370 + k * 25, 280, 20, 16, 2);
  slot('house', 0, 300, 60, 16, 16, 0);
  slot('shop', 0, 200, 124, 20, 16, 0, 'The Office');
  const places = [
    { name: 'The Shop', kind: 'shop', x: 162, z: 202, plot: 9, work: [careers[0].id, careers[1].id], area: 0 },
    { name: 'The Office', kind: 'office', x: 210, z: 130, plot: 14, area: 0 },
    { name: 'No. 2', kind: 'cafe', x: 84, z: 110, plot: 1, work: [careers[2].id, careers[3].id], area: 0 },
  ];
  const centrePoly: [number, number][] = [[60, 108], [220, 108], [220, 134], [60, 134]];
  const landscape = { ...DEFAULT_LANDSCAPE, hills: 4, rise: 40, slope: 0.4, mountains: 30 };
  const options = { town: 'village', villages: 'few', hills: 'mountains', woods: 'some' };
  const draft = {
    name: 'Follow',
    width: W,
    depth: D,
    seed: 77,
    world: { kind: 'heath', tagline: '', landscape, options },
    slots,
    roads,
    greens: [],
    households: [],
    shells: [{ slot: 3 }, { slot: 9 }, { slot: 12 }],
    open: {
      areas: [{ name: 'Follow', kind: 'hamlet', x: 40, z: 90, w: 230, d: 140 }, { name: 'Up', kind: 'hamlet', x: 360, z: 270, w: 110, d: 40 }],
      zones,
      water: M.rle(mask),
      pads: { 0: 1, 3: 2, 9: 3, 12: 4 },
      parking: [],
      places,
      carParks: [{ area: 0, poly: [[150, 230], [160, 230], [160, 240]], sign: [0, 0, 0], serves: 9 }, { area: 0, poly: [[0, 0], [1, 0], [1, 1]], sign: [0, 0, 0], serves: 14 }],
      heights: { cell, cols: gc, rows: gr, h },
      highStreets: [{ area: 0, poly: centrePoly, road: 0, s0: 20, s1: 180, band: 14 }],
      centre: [{ area: 0, poly: centrePoly }],
    },
  };
  const preview = (d: typeof draft) => ({
    width: d.width,
    depth: d.depth,
    plots: d.slots.map((s, i) => ({ id: i, name: s.name, x: s.x, z: s.z, w: s.w, d: s.d, public: s.kind !== 'house', entry: null, house: null, angle: 0 })),
    meta: { roads: d.roads, areas: d.open.areas, facing: d.slots.map((s) => s.facing), world: { kind: 'heath', landscape, options } },
    junctions: [],
  });
  const dumpDraft = (d: typeof draft) => ({
    slots: d.slots,
    roads: d.roads,
    shells: d.shells,
    diagnostics: (d as { diagnostics?: unknown }).diagnostics,
    open: { ...d.open, heights: undefined, land: (d.open as { land?: Land }).land && { h: (d.open as { land?: Land }).land!.h, wl: (d.open as { land?: Land }).land!.wl, cover: (d.open as { land?: Land }).land!.cover } },
  });
  const bare = F.seedBare(draft as never);
  const smooth = F.smoothHeights(bare);
  const world = preview(draft);
  const gentleLand = { ...bare, h: bare.h.slice() };
  const planes = F.gentleUnder(gentleLand, world as never, slots.map((s) => s.area as number));
  let seeded: Land | null = null;
  const laid = F.withLand(draft as never, world as never, (l) => (seeded = l));
  const easedLaid = F.withLand(draft as never, world as never, undefined, [roads[2], roads[5]]);
  const graded = (laid.open as { land: Land }).land;
  const measure = F.measureLand(world as never, graded, seeded!);
  const measured = { ...measure, pads: [...measure.pads], roads: [...measure.roads], over: { pads: [...measure.over.pads], roads: [...measure.over.roads] } };
  const opened = { ...bare, cover: bare.cover.slice() };
  const openZones = F.openUnderBuilt(opened, world as never, zones as never).zones;
  const settled = F.settleLand(draft as never, preview as never, undefined, careers);
  const kept = F.settleLand(draft as never, preview as never, undefined, careers, { keepRoads: true });
  // Step 2: a plan on the land as laid, then a lot on the village's hill, then a steep street.
  const plan = { ...settled.draft, open: { ...settled.draft.open!, land: seeded! } };
  const s1 = { ...plan, slots: [...plan.slots, { index: plan.slots.length, kind: 'house', area: 1, template: 'cottage', name: 'Hill Top', x: 395, z: 312, w: 20, d: 20, facing: 0, lot: 'small' }] };
  const s2 = { ...s1, roads: [...s1.roads, line([300, 200], [330, 330], 7, 'street', ['dead', 'dead'], { name: 'Steep Lane' })] };
  const edit = F.settleEdit(s2 as never, preview as never, undefined, [plan, s1, s2] as never);
  const editBefore = F.settleEdit(s2 as never, preview as never, [], [plan, s1, s2] as never);
  const words = (['climb', 'cut', 'edge', 'edgePad'] as const).map((what) => F.overWords({ what, by: 0.2134, most: 0.08 }, 'Mill Lane', 'lane'));
  write('follow.json', {
    draft: { ...draft, open: { ...draft.open, heights: { ...draft.open.heights, h: Array.from(h) } } },
    bare: { h: bare.h, wl: bare.wl, cover: bare.cover },
    smooth,
    planes,
    gentle: gentleLand.h,
    laid: dumpDraft(laid as never),
    eased: (easedLaid.open as { land: Land }).land.h,
    seeded: seeded!.h,
    measured,
    openZones,
    opened: opened.cover,
    settled: { draft: dumpDraft(settled.draft as never), marks: settled.marks },
    kept: { draft: dumpDraft(kept.draft as never), marks: kept.marks },
    edit: { draft: dumpDraft(edit.draft as never), refused: edit.refused, marks: edit.marks, step: edit.step, s1: s1.slots.at(-1), s2: s2.roads.at(-1) },
    editBefore: { refused: editBefore.refused, marks: editBefore.marks, step: editBefore.step },
    words,
    removed: dumpDraft({ ...(F as never as Record<string, never>), ...{} } && (await import('../../../../web/src/game/edit/lots.ts')).removeLots(draft as never, new Set([0, 3, 9])) as never),
  });
}
