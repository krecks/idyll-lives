// Goldens for the Rust street port (S-06): the street, its buildings, fences and decks built by the TS, their counts and
// weighted sums, the worlds they were built for, and each chunk as the TS tests string it (`drawn`), hashed.
// Regenerate with `cd web && nice -n 19 bun ../crates/client/scene/src/street/tests/golden.ts`, which writes golden.json here.
import { writeFileSync } from 'node:fs';

Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' }, requestAnimationFrame: () => 0, window: { addEventListener: () => {}, removeEventListener: () => {} } });
const R = '../../../../../../web/src/';
const T = '../../../../../../web/tests/';
const { Geo } = await import(`${R}render/shared/geometry.ts`);
const { HousePlanner } = await import(`${R}render/shared/house.ts`);
const St = await import(`${R}render/shared/street.ts`);
const Tb = await import(`${R}render/shared/townBuildings.ts`);
const Bd = await import(`${R}render/shared/buildingDress.ts`);
const Fe = await import(`${R}render/shared/fences.ts`);
const Sf = await import(`${R}render/shared/shownFences.ts`);
const Sg = await import(`${R}render/shared/signals.ts`);
const L = await import(`${R}game/land.ts`);
const { realTown } = await import(`${T}fixtures/realTown.ts`);
const { streetTown } = await import(`${T}support/streetWorld.ts`);

const sum = (a: ArrayLike<number>) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * ((i % 7) + 1); return s; };
const stat = (g: any) => (g ? { v: g.pos.length / 3, t: g.idx.length / 3, pos: sum(g.pos), nor: sum(g.nor), uv: sum(g.uv), col: sum(g.col), cut: sum(g.cut), idx: sum(g.idx) } : null);
const rep = (_k: string, v: unknown) => (typeof v === 'number' && !Number.isFinite(v) ? String(v) : ArrayBuffer.isView(v) ? Array.from(v as any) : v instanceof Map ? [...v] : v instanceof Set ? [...v] : v);
const out: Record<string, any> = {};

// ---- the town view's buildings -------------------------------------------------------------
{
  const flat = () => 0;
  const slope = (x: number, z: number) => x * 0.5 + z * 0.1;
  const uses = ['house', 'terrace', 'flats', 'shop', 'cafe', 'restaurant', 'office', 'school', 'church', 'hall', 'workshop', 'farm'];
  const roofs = ['gable', 'hip', 'flat', 'mansard'];
  const looks: any[] = [];
  uses.forEach((use, i) => {
    const look = { use, storeys: 2, roof: roofs[i % 4], look: i * 5 + 1 };
    const box: [number, number, number, number] = i % 2 ? [10 + i, 20, 22 + i, 29.5] : [3, 4 + i, 11, 21 + i];
    const hours = i % 3 === 0 ? { open: 540, close: 1080, days: 127 } : undefined;
    const t = Tb.lotLookBuilding(box, look, (i % 4) + 0.6, i % 2 ? 1.5 : 0, i % 3 ? slope : flat, hours, i % 5 < 3);
    const far = new Geo();
    Tb.farBuilding(far, t);
    looks.push({ box, look, storeys: (i % 4) + 0.6, pad: i % 2 ? 1.5 : 0, slope: !!(i % 3), hours, flats: i % 5 < 3, t, far: stat(far), lit: [0, 300, 600, 1000, 1200, 1430].map((m) => [Tb.litAt(t, m, i % 7), Tb.litAt(t, m, i % 7, 'place'), Tb.litAt(t, m, i % 7, 'flats')]) });
  });
  const houses = [
    { id: 3, chunk: 0, box: [10, 20, 18, 30], storeys: 2, wall: '#ECE6D8', roof: '#5C626A', shape: 'hip', parts: [{ box: [10, 20, 18, 30], from: 0, to: 6, rise: 2.4 }], pad: 0 },
    { id: 4, chunk: 1, box: [10, 20, 18, 30], storeys: 2, wall: '#ECE6D8', roof: '#5C626A', shape: 'gable', parts: [{ box: [10, 20, 16, 30], from: 0, to: 6, rise: 2.4 }, { box: [16, 20, 18, 26], from: 0, to: 3, rise: 0.5, wall: '#808080' }, { box: [10, 20, 14, 25], from: 3, to: 6, rise: 1.2 }], pad: 2.5 },
    { id: 5, chunk: 2, box: [42.93, 4.93, 53.07, 14.07], storeys: 2, wall: '#ffffff', roof: '#000000', shape: 'flat', parts: [{ box: [42.93, 4.93, 53.07, 14.07], from: 0, to: 3, rise: 2 }], pad: 1, look: { use: 'church', storeys: 2, roof: 'gable', look: 0 }, hours: { open: 540, close: 1080, days: 127 } },
  ];
  const lots = houses.map((h) => ({ h, up: Tb.lotBuilding(h as any, slope, true), down: Tb.lotBuilding(h as any, slope, false) }));
  const u = Tb.unitMeshes();
  out.townBuildings = { looks, lots, units: Object.fromEntries(['walls', ...Tb.ROOFS].map((k) => [k, stat((u as any)[k])])), home: Array.from({ length: 49 }, (_, i) => Tb.homeLights(i * 30 - 30)) };
}

// ---- buildings dressed ---------------------------------------------------------------------
{
  const flat = () => 0;
  const cases: any[] = [];
  const uses = ['house', 'terrace', 'flats', 'shop', 'cafe', 'restaurant', 'office', 'school', 'church', 'hall', 'workshop', 'farm'];
  const roofs = ['gable', 'hip', 'flat', 'mansard'];
  uses.forEach((use, i) => {
    for (const k of [0, 1, 2]) {
      const storeys = 1 + ((i + k) % 3);
      const w = 9 + ((i * 3 + k) % 11);
      const d = 7 + ((i + k * 2) % 6);
      const [cx, cz] = [100 + i, 50 - k];
      const box: [number, number, number, number] = k === 1 ? [cx - d / 2, cz - w / 2, cx + d / 2, cz + w / 2] : [cx - w / 2, cz - d / 2, cx + w / 2, cz + d / 2];
      const look = { use, storeys, roof: roofs[(i + k) % 4], look: i * 3 + k };
      const t = Tb.lotLookBuilding(box, look, storeys, k * 0.7, flat, undefined, k !== 2);
      const to: [number, number] | null = k === 0 ? null : k === 1 ? [cx + 20, cz] : [cx, cz + 30];
      const door: [number, number] | null = k === 2 ? [cx + 1.5, cz + d / 2] : null;
      const flatsDoor: [number, number] | null = k === 2 ? [cx - w / 2 + 1.4, cz + d / 2] : null;
      const dress = Bd.dressBuilding(t, use, to, door, flatsDoor);
      cases.push({ box, look, storeys, pad: k * 0.7, flats: k !== 2, to, door, flatsDoor, t, front: Bd.frontSide(t, to), parts: dress.parts.map((p: any) => [p.name, p.surface.key, p.cast, stat(p.geo)]), panes: dress.panes.map(stat) });
    }
  });
  out.dress = cases;
}

// ---- fences ---------------------------------------------------------------------------------
{
  const STYLES = [
    { id: 'picket', label: 'Picket', kind: 'picket', color: '#ffffff' },
    { id: 'rails', label: 'Rails', kind: 'rails', color: '#7C6146', height: 1.1 },
    { id: 'slats', label: 'Slats', kind: 'slats', color: '#A08060', height: 1.6 },
    { id: 'iron', label: 'Iron', kind: 'iron', color: '#2B2D30', height: 1.2 },
    { id: 'stone', label: 'Stone', kind: 'stone', color: '#9A9488', height: 0.8 },
    { id: 'hedge', label: 'Hedge', kind: 'hedge', color: '#2f5a2a' },
  ];
  const runs: any[] = [];
  for (let s = 0; s < STYLES.length; s++) {
    const fences: any[] = [];
    for (let x = 0; x < 4; x++) fences.push({ axis: 'h', x: x + s * 10, z: 5, kind: x === 2 ? 'gate' : 'fence', style: s });
    for (let z = 5; z < 8; z++) fences.push({ axis: 'v', x: s * 10, z, kind: z === 6 ? 'gate' : 'fence', style: s });
    const walls = Fe.wallCorners([{ axis: 'v', x: s * 10 + 4, z: 5 }]);
    const ground = (x: number, z: number) => x * 0.05 + z * 0.02;
    const plan = Fe.planFences(fences, STYLES, { hedgeBoxes: s === 5, wallAt: (x: number, z: number) => walls.has(`${x}:${z}`), ground })!;
    const p = new St.Painter(new Geo());
    Fe.writeFences(p, fences.slice(1), STYLES, { gates: null, hedges: [], postsFrom: fences, postHere: (x: number) => x % 2 === 0 });
    runs.push({ fences, geo: stat(plan.geo), gates: plan.gates.map((g: any) => ({ ...g, rest: sum(g.rest), restNormals: sum(g.restNormals), swung: sum(Fe.swungGate(g, 0.6, -1).pos) })), hedges: plan.hedges, part: stat(p.geo) });
  }
  out.fences = { styles: STYLES, runs, hedgeAt: [[1.5, 2, 'h'], [3, 4.5, 'v'], [10.5, 20, 'h']].map(([x, z, a]) => Fe.hedgeAt(x as number, z as number, a as any)) };
}

// ---- signals --------------------------------------------------------------------------------
{
  const h = Sg.pedestrianHead();
  out.signals = { housing: stat(h.housing), walk: stat(h.walk), dontWalk: stat(h.dontWalk) };
}

// ---- decks ----------------------------------------------------------------------------------
{
  const line = (x0: number, z0: number, x1: number, z1: number, n: number) => Array.from({ length: n + 1 }, (_, i) => [x0 + ((x1 - x0) * i) / n, z0 + ((z1 - z0) * i) / n] as [number, number]);
  const bent = [...line(0, 0, 30, 0, 30), ...line(30, 0, 50, 20, 28).slice(1)];
  const decks: any = {};
  const one = (f: (p: any) => void) => {
    const p = new St.Painter(new Geo());
    f(p);
    return stat(p.geo);
  };
  const heights = { deck: (u: number) => 1 + u * 0.05, ground: (x: number, z: number) => -2 - x * 0.01 + z * 0.02, stops: [7.5, 21, 33] };
  decks.bridgeFlat = one((p) => St.bridge(line(0, 0, 37, 0, 37), 7, () => p));
  decks.bridgeBent = one((p) => St.bridge(bent, 9, () => p));
  decks.bridgeHigh = one((p) => St.bridge(bent, 9, () => p, { deck: heights.deck, bed: heights.ground, stops: heights.stops }));
  decks.overFlat = one((p) => St.overpass(line(0, 0, 70, 0, 70), 7, () => p));
  decks.overHigh = one((p) => St.overpass(line(0, 0, 70, 10, 70), 9, () => p, { deck: (u: number) => 6 + u * 0.01, ground: heights.ground, stops: heights.stops }, { clear: [[30, 40]] }));
  decks.overInner = one((p) => St.overpass(bent, 11, () => p, { deck: () => 6, ground: () => 0 }, { inner: 1, innerApron: 1.5 }));
  decks.overSolid = one((p) => St.overpass(line(0, 0, 40, 0, 40), 7, () => p, { deck: (u: number) => u * 0.1, ground: () => 0 }, { solid: true, inner: -1 }));
  decks.piers = [St.pierStations(100, 5, []), St.pierStations(100, 5, [[18, 24]]), St.pierStations(60, 3, [[0, 4], [28, 33]]), St.pierStations(20, 1, [])];
  out.decks = decks;
}

// ---- the street -------------------------------------------------------------------------------
const LOTS = 12;
const LOT_W = 20;
function town(objects: any[] = []): any {
  const plots: any[] = [];
  const paths: any[] = [];
  const facing: number[] = [];
  for (let i = 0; i < LOTS; i++) {
    for (const north of [true, false]) {
      const x = i * LOT_W;
      const z = north ? 0 : 26;
      const id = plots.length;
      const house: [number, number, number, number] = north ? [x + 3, 5, x + 13, 14] : [x + 4, 31, x + 14, 40];
      const door = x + 8;
      plots.push({ id, name: `${id}`, x, z, w: LOT_W, d: 20, public: i === 5 && north, entry: [door + 0.5, north ? 18 : 28], house: i === 5 && north ? undefined : house });
      paths.push(north ? { x: door, z: 14, w: 1, d: 6 } : { x: door, z: 26, w: 1, d: 5 });
      paths.push(north ? { x: x + 14.6, z: 9.6, w: 3, d: 10.4 } : { x: x + 15.6, z: 26, w: 3, d: 10.4 });
      facing.push(north ? 2 : 0);
    }
  }
  const [w, d] = [LOTS * LOT_W, 46];
  return { width: w, depth: d, objects, plots, rooms: new Array(w * d).fill(0), openings: [], walls: [], households: [], sims: [], exits: [], meta: { kind: 'town', name: 'Test', streets: [], paths, facing, seed: 1, roads: [{ points: [[-10, 23], [w + 10, 23]], width: 6, ends: ['out', 'out'] }] } };
}
function streets(roads: readonly number[]): any {
  const base = town();
  const plots: any[] = [];
  const paths: any[] = [];
  const facing: number[] = [];
  for (const rz of roads) {
    for (let i = 0; i < LOTS; i++) {
      for (const north of [true, false]) {
        const x = i * LOT_W;
        const z = north ? rz - 23 : rz + 3;
        const id = plots.length;
        const house: [number, number, number, number] = north ? [x + 3, z + 5, x + 13, z + 14] : [x + 4, z + 5, x + 14, z + 14];
        const door = x + 8;
        plots.push({ id, name: `${id}`, x, z, w: LOT_W, d: 20, public: false, entry: [door + 0.5, north ? z + 18 : z + 2], house });
        paths.push(north ? { x: door, z: z + 14, w: 1, d: 6 } : { x: door, z, w: 1, d: 5 });
        facing.push(north ? 2 : 0);
      }
    }
  }
  const depth = Math.max(...roads) + 23;
  return { ...base, depth, plots, rooms: new Array(base.width * depth).fill(0), meta: { ...base.meta, paths, facing, roads: roads.map((z) => ({ points: [[-10, z], [base.width + 10, z]], width: 6, ends: ['out', 'out'] })) } };
}
const thing = (id: number, x: number, z: number) => ({ id, def: 'gardenBench', x, z, w: 2, d: 1, rot: 0 });
const objects = [thing(1, 44, 2), thing(2, 61, 30), thing(3, 141, 3)];
const onLand = (world: any, seeded: 'follow' | 'drawn' = 'follow'): any => {
  const land = L.blankLand(world.width, world.depth, seeded);
  for (let j = 0; j < land.rows; j++) for (let i = 0; i < land.cols; i++) land.h[j * land.cols + i] = Math.round((0.06 * i + 0.03 * j) * L.LAND_CELL * 100);
  return { ...world, meta: { ...world.meta!, land: L.encodeLand(land) } };
};
const withCountry = (country: boolean): any => {
  const base = town(objects);
  const [w, d] = [400, 200];
  const main = { points: [[-10, 23], [390, 23]], width: 6, ends: ['out', 'out'] };
  const away = { points: [[320, 26], [320, 110], [330, 190]], width: 5, ends: ['join', 'out'], kind: 'country' };
  return { ...base, width: w, depth: d, rooms: new Array(w * d).fill(0), meta: { ...base.meta!, roads: country ? [main, away] : [main] } };
};
const parked = (w: any): any => ({ ...w, cars: w.plots.flatMap((p: any, i: number) => (p.public ? [] : [{ plot: i, x: p.x + 16, z: p.z + 10, yaw: 0, body: i % 3, paint: i % 4 }])) });
function porchTown(): any {
  const lots = [
    { r: { x: 0, z: 0, w: 20, d: 20 }, house: [3, 5, 14, 14], door: 8 },
    { r: { x: 20, z: 0, w: 18, d: 20 }, house: [24, 6, 33, 15], door: 28 },
  ];
  const plots = lots.map((l, id) => ({ id, name: `${id}`, ...l.r, public: false, entry: [l.door + 0.5, 18], house: l.house }));
  const paths = lots.map((l) => ({ x: l.door, z: l.house[3], w: 1, d: 20 - l.house[3] }));
  const walls: any[] = [];
  const openings: any[] = [];
  lots.forEach((l) => {
    const [x0, z0, x1, z1] = l.house;
    for (let x = x0; x < x1; x++) walls.push({ axis: 'h', x, z: z0 }, { axis: 'h', x, z: z1 });
    for (let z = z0; z < z1; z++) walls.push({ axis: 'v', x: x0, z }, { axis: 'v', x: x1, z });
    openings.push({ axis: 'h', x: l.door, z: z1, kind: 'door' });
  });
  const porches = lots.map((l, i) => ({ plot: i, axis: 'h', x: l.door, z: l.house[3], out: 1 }));
  return { width: 38, depth: 26, objects: [], plots, rooms: new Array(38 * 26).fill(0), openings, walls, households: [], sims: [], exits: [], porches, porchPieces: [{ plot: 0, kind: 'canopy', x: 4, z: 14, w: 2, d: 2, rot: 0 }, { plot: 1, kind: 'post', x: 22, z: 16, w: 1, d: 1, rot: 0 }], meta: { kind: 'town', name: 'Test', streets: [], paths, facing: [2, 2], seed: 1, home: 0 } };
}
const shop = (() => {
  const world = realTown();
  world.plots[0] = { ...world.plots[0], public: true, kind: 'shop' };
  world.openings = [...world.openings, { axis: 'h', x: 7, z: 17, kind: 'door' }];
  world.meta!.lotLooks = { 0: { use: 'shop', storeys: 2, roof: 'flat', look: 3 } };
  world.meta!.places = [{ name: 'Mill Stores', kind: 'shop', x: 13.5, z: 17.5, plot: 0, hours: { open: 540, close: 1080, days: 127 }, area: 0 }];
  return world;
})();

const look = () => ({ model: 'model.gardenBench', footprint: [2, 1] as [number, number], standIn: 'box' as never });
const OPTIONS: Record<string, any> = {
  game: { has: () => true, entry: () => undefined, lived: true, ground: true, look },
  plain: { has: () => true, entry: () => undefined, lived: false },
  overview: { has: () => true, entry: () => undefined, lived: true, ground: false, look },
};
const drawnOf = (c: any): string => {
  const r = (v: number) => (Math.round(v * 1000) / 1000 + 0).toFixed(3);
  const geo = (pos: ArrayLike<number>) => Array.from(pos, r).join(',');
  return JSON.stringify([
    c.silhouettes.parts.map((p: any) => [p.name, geo(p.geo.pos)]),
    c.silhouettes.homes.map((h: any) => geo(h.panes.pos)),
    [c.walk, c.props, c.glow, c.pools, c.shadows].map((g: any) => geo(g.pos)),
    c.lot && geo(c.lot.props.pos),
    [...c.batches].map(([k, l]: any) => [k, l.map((i: any) => i.map((v: any) => r(v ?? 0)).join(' '))]),
    c.ground.map((g: any) => [g.name, geo(g.geo.pos)]),
  ]);
};
const fnv = (s: string) => {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
};
const chunkStat = (c: any) => ({
  drawn: fnv(drawnOf(c)),
  parts: c.silhouettes.parts.map((p: any) => [p.name, stat(p.geo)]),
  homes: c.silhouettes.homes.map((h: any) => stat(h.panes)),
  lamps: c.silhouettes.lamps,
  walk: stat(c.walk),
  props: stat(c.props),
  glow: stat(c.glow),
  pools: stat(c.pools),
  shadows: stat(c.shadows),
  lot: c.lot && { parts: c.lot.silhouettes.parts.map((p: any) => [p.name, stat(p.geo)]), props: stat(c.lot.props), glow: stat(c.lot.glow), pools: stat(c.lot.pools), porches: c.lot.porches.map((p: any) => [p.look, stat(p.props), stat(p.glow), stat(p.pools)]) },
  batches: [...c.batches].map(([k, l]: any) => [k, l.length, sum(l.flat().map((v: any) => v ?? 0))]),
  ground: c.ground.map((g: any) => [g.name, g.material, !!g.paint, !!g.toned, stat(g.geo)]),
  specs: c.specs.map((s: any) => [s.x0, s.z0, s.x1, s.z1, s.front, s.door ?? null, s.garage ?? null, !!s.dressingOnly, !!s.home, s.cover ?? null]),
  buildings: c.buildings.map((b: any) => [b.t.cx, b.t.cz, b.t.top, b.panes.map(stat)]),
});
const worlds: Record<string, any> = {
  town: town(objects),
  streets: streets([23, 69, 115]),
  land: onLand(town(objects)),
  drawn: onLand(town(objects), 'drawn'),
  country: withCountry(true),
  countryLand: onLand(withCountry(true)),
  cars: parked(onLand(town(objects))),
  porch: porchTown(),
  poles: streetTown(23, 7, { lightPoles: [[10.5, 19.45, 0], [29.5, 26.55, Math.PI]], taxiBays: [[24, 19.6, 1.4]] }),
  pull: streetTown(23, 6, { pullOverStreets: [{ road: 0, keep: 0.5 }] }),
  real: realTown(),
  shop,
};
const runs: [string, string, 'game' | 'town', number][] = [
  ['town', 'game', 'game', -1],
  ['town', 'game', 'game', 4],
  ['town', 'game', 'town', -1],
  ['town', 'overview', 'town', -1],
  ['streets', 'game', 'game', 7],
  ['land', 'game', 'game', -1],
  ['land', 'game', 'game', 16],
  ['drawn', 'game', 'game', -1],
  ['country', 'game', 'game', -1],
  ['countryLand', 'game', 'town', -1],
  ['cars', 'game', 'town', -1],
  ['porch', 'plain', 'game', 0],
  ['porch', 'plain', 'game', 1],
  ['porch', 'plain', 'town', 0],
  ['poles', 'plain', 'town', -1],
  ['pull', 'plain', 'town', -1],
  ['real', 'game', 'game', -1],
  ['real', 'game', 'game', 0],
  ['shop', 'game', 'game', -1],
];
out.street = {
  worlds,
  fences: Object.fromEntries(Object.entries(worlds).map(([k, w]) => [k, Sf.shownFences(w, [])])),
  runs: runs.map(([world, opts, mode, focus]) => {
    const street = new St.TownStreet(new HousePlanner(), worlds[world], OPTIONS[opts], mode);
    const ids = street.chunkIds();
    const far = ids.map((id: number) => {
      const f = street.farChunk(id, focus);
      return f && stat(f.geo);
    });
    return { world, opts, mode, focus, ids, chunks: ids.map((id: number) => chunkStat(street.chunk(id, focus))), far, ranks: street.rankSpots(), houses: street.townHouses(focus).map((h: any) => [h.chunk, h.plot.id, h.pad]) };
  }),
};

writeFileSync(new URL('./golden.json', import.meta.url), JSON.stringify(out, rep));
console.log('golden.json written');
