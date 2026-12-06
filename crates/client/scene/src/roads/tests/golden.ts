// Goldens for the Rust road port (S-05): meshes built by the TS, their counts and weighted sums, and the small answers.
// Regenerate with `cd web && nice -n 19 bun ../crates/client/scene/src/roads/tests/golden.ts`, which writes golden.json here.
import { writeFileSync } from 'node:fs';

Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
const R = '../../../../../../web/src/';
const { Geo } = await import(`${R}render/shared/geometry.ts`);
const roadsMod = await import(`${R}render/shared/roads.ts`);
const Mw = await import(`${R}render/shared/motorway.ts`);
const Mk = await import(`${R}render/shared/markings.ts`);
const Pv = await import(`${R}render/shared/paving.ts`);
const Tp = await import(`${R}render/shared/townPaving.ts`);
const Sg = await import(`${R}render/shared/streetGround.ts`);
const Pd = await import(`${R}render/shared/pads.ts`);
const Cr = await import(`${R}render/shared/countryRoads.ts`);
const Ok = await import(`${R}render/shared/overviewKeys.ts`);
const Ns = await import(`${R}render/shared/nature.ts`);
const Ls = await import(`${R}render/shared/landSurface.ts`);
const Bs = await import(`${R}render/shared/builtSurface.ts`);
const J = await import(`${R}render/shared/junctions.ts`);
const F = await import(`${R}render/roadHierarchyFixture.ts`);
const { plansOf } = await import('../../../../../../web/tests/fixtures/junctions.ts');
const { realTown } = await import('../../../../../../web/tests/fixtures/realTown.ts');
const L = await import(`${R}game/land.ts`);

const sum = (a: ArrayLike<number>) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * ((i % 7) + 1); return s; };
const stat = (g: any) => (g ? { v: g.pos.length / 3, t: g.idx.length / 3, pos: sum(g.pos), nor: sum(g.nor), uv: sum(g.uv), col: sum(g.col), cut: sum(g.cut), idx: sum(g.idx) } : null);
const rep = (_k: string, v: unknown) => (typeof v === 'number' && !Number.isFinite(v) ? String(v) : ArrayBuffer.isView(v) ? Array.from(v as any) : v);
const out: Record<string, any> = {};

// The hierarchy fixture's roads, drawn worn with its junctions, with and without deck levels.
{
  const h = F.roadHierarchy();
  const plans = plansOf(h.roads);
  const roads = h.roads;
  const worn = (ri: number) => (roads[ri].kind === 'motorway' || roads[ri].kind === 'ramp' ? J.carriageway(roads[ri]) / 2 : roads[ri].width / 2 - 1.35);
  const m = roadsMod.roadMeshes(roads, null, 0, { marks: new Geo(), median: new Geo() }, 'both', plans, worn, Mw.deckLevels(roads));
  const clip = roadsMod.roadMeshes(roads, { x: 100, z: 50, w: 80, d: 80 }, 5, { marks: new Geo() }, 'both', plans, worn, Mw.deckLevels(roads));
  const plain = roadsMod.roadMeshes(roads, null, 0, {}, 'both', []);
  const low = new Geo();
  Mw.lowDecks(low, roads, Mw.deckLevels(roads), true, roadsMod.bridgeSpans);
  const pairs = [...Mw.motorwayPairs(roads)].map(([k, p]: any) => [k, p.other, p.side, p.verge]);
  const bars = Mw.allBarriers(roads).map((b: any) => ({ a: b.a, b: b.b, runs: b.runs.map((r: any) => r.length) }));
  const lv = Mw.deckLevels(roads)!;
  out.hierarchy = {
    roads,
    worn: m && { surface: stat(m.surface), walk: stat(m.walk), shadows: stat(m.shadows), marks: stat(m.marks), median: stat(m.median) },
    clip: { surface: stat(clip.surface), walk: stat(clip.walk), shadows: stat(clip.shadows), marks: stat(clip.marks) },
    plain: { surface: stat(plain.surface), walk: stat(plain.walk), shadows: stat(plain.shadows) },
    low: stat(low),
    pairs,
    bars,
    signs: Mw.signSpots(roads, lv),
    layouts: roads.map((_: any, i: number) => Mk.laneLayout(roads, i)),
    stretches: roads.map((r: any) => Mk.junctionStretches(r, plans)),
    heights: roads.map((r: any) => [0, 10, 50, 120, 300, 470].map((s) => lv.road(r, s))),
    lifted: roads.map((r: any) => Mw.liftedStretches(r, lv)),
    exits: roadsMod.townExits({ meta: { roads }, width: h.width } as any),
    tiles: [...roadsMod.roadTiles(roads, 480, 320)].reduce((a: number, v: number) => a + v, 0),
    levelStops: roads.slice(0, 4).map((r: any) => roadsMod.levelStops(r).length),
  };
  const bg = new Geo();
  const run = Mw.allBarriers(roads)[0].runs[0];
  Mw.barrier(bg, run, () => 1.5);
  const bp = new Geo();
  Mw.barrier(bp, run, () => 0, true);
  out.barrier = { full: stat(bg), plain: stat(bp) };
}

// Junction scenes: a T, a crossroads, a country T, an avenue's crossing, drawn worn.
{
  const line = (x0: number, z0: number, x1: number, z1: number, n: number) => Array.from({ length: n + 1 }, (_, i) => [x0 + ((x1 - x0) * i) / n, z0 + ((z1 - z0) * i) / n]);
  const scenes: Record<string, any[]> = {
    t: [{ points: line(0, 50, 100, 50, 100), width: 7, ends: ['out', 'out'] }, { points: line(50, 50, 50, 90, 40), width: 6, ends: ['join', 'dead'], kind: 'lane' }],
    cross: [{ points: line(0, 50, 100, 50, 100), width: 7, ends: ['out', 'out'] }, { points: line(50, 0, 50, 100, 100), width: 7, ends: ['out', 'out'] }],
    country: [{ points: line(0, 50, 100, 50, 100), width: 7, ends: ['out', 'out'] }, { points: line(50, 50, 50, 120, 70), width: 6, ends: ['join', 'out'], kind: 'country' }],
    avenue: [{ points: line(0, 50, 120, 50, 120), width: 14, ends: ['out', 'out'], kind: 'avenue' }, { points: line(60, 0, 60, 100, 100), width: 7, ends: ['out', 'out'] }],
    loop: [{ points: [...line(20, 20, 60, 20, 40), ...line(60, 20, 60, 60, 40).slice(1), ...line(60, 60, 20, 60, 40).slice(1), ...line(20, 60, 20, 20, 40).slice(1)], width: 6, ends: ['loop', 'loop'], kind: 'lane' }],
  };
  out.scenes = {};
  for (const [name, roads0] of Object.entries(scenes)) {
    const roads = roadsMod.townRoads({ meta: { roads: roads0 } } as any);
    const trimmed = (await import(`${R}game/roads.ts`)).trimJoins(roads);
    const plans = plansOf(trimmed);
    const worn = (ri: number) => J.carriageway(trimmed[ri]) / 2;
    const m = roadsMod.roadMeshes(trimmed, null, 0, { marks: new Geo(), median: new Geo() }, 'both', plans, worn);
    const k = new roadsMod.Kerb(trimmed[0], 0, 1, roadsMod.roadIndex(trimmed), J.JunctionCuts.of(plans));
    out.scenes[name] = { roads: trimmed, surface: stat(m.surface), walk: stat(m.walk), shadows: stat(m.shadows), marks: stat(m.marks), median: stat(m.median),
      kerb: { length: k.length, at: [0, 10, 33.3, 90].map((s) => k.at(s, 0.5)), yaw: [0, 33].map((s) => k.yaw(s)), open: [0, 10, 49, 51, 60, 99].map((s) => k.open(s)), along: k.along(30, 55) },
      walkStops: roadsMod.walkStops(roads0.length ? trimmed : []).length };
  }
}

// A land the town follows: the landSurface test's world, drawn on its levels, its pads and the lots filled.
{
  const [W, D] = [200, 120];
  const roads = [{ points: [[0, 40], [200, 40]], width: 11, kind: 'street', ends: ['out', 'out'] }, { points: [[100, 45.5], [100, 118]], width: 9, kind: 'lane', ends: ['join', 'dead'] }];
  const plots: any[] = [], paths: any[] = [], facing: number[] = [];
  for (let i = 0; i < 8; i++) {
    const x = i * 24 + 2;
    if (x + 20 > 95 && x < 106) continue;
    plots.push({ id: plots.length, name: '', x, z: 12, w: 20, d: 22, public: false });
    paths.push({ x: x + 9, z: 34, w: 2, d: 0.5 });
    facing.push(2);
  }
  plots.push({ id: plots.length, name: '', x: 112, z: 60, w: 20, d: 24, public: false });
  facing.push(1);
  const land = L.blankLand(W, D, 'follow');
  for (let j = 0; j < land.rows; j++) for (let i = 0; i < land.cols; i++) land.h[j * land.cols + i] = Math.round((0.06 * i * L.LAND_CELL + 2 * Math.sin((j * L.LAND_CELL) / 9)) * 100);
  const world: any = { width: W, depth: D, plots, objects: [], rooms: [], walls: [], openings: [], households: [], sims: [], exits: [], meta: { seed: 1, name: 'Slope', roads, paths, facing, world: { landscape: { slope: 0.5 } }, land: L.encodeLand(land) } };
  const surface = Ls.surfaceOf(world)!;
  const levels = new Ls.Levels(surface, world.meta.roads);
  const junctions = J.junctionsOf(world, world.meta.roads);
  const m = roadsMod.roadMeshes(world.meta.roads, null, 0, {}, 'both', junctions, undefined, levels);
  const w2 = roadsMod.roadMeshes(world.meta.roads, null, 0, { marks: new Geo() }, 'both', junctions, (ri: number) => J.carriageway(world.meta.roads[ri]) / 2, levels);
  const pads = Pd.padsOf(surface, plots.length);
  const mask = Pd.padMask(pads, W, D);
  const landAt = (x: number, z: number) => 0.05 * x - 0.02 * z;
  const gs = Pd.padGeometry(landAt, pads, (x: number) => Math.floor(x / 64), (x: number, z: number, _y: number, o: any) => ((o.r = x / 200), (o.g = z / 120), (o.b = 0.5), 0.5 + x / 400), (x: number, z: number) => [x / 8, z / 8]);
  const filled = Ns.lotsFilled(surface, plots.length);
  out.land = {
    h: Array.from(land.h), W, D, roads, plots, paths, facing,
    follows: Ls.follows(world),
    m: { surface: stat(m.surface), walk: stat(m.walk), shadows: stat(m.shadows) },
    w2: { surface: stat(w2.surface), walk: stat(w2.walk), shadows: stat(w2.shadows), marks: stat(w2.marks) },
    junction: levels.junction({ x: 100, z: 40 }), junctionHeights: surface.junctionHeights.length,
    road: [0, 25, 100, 150, 199].map((s) => levels.road(roads[0] as any, s)),
    padCount: pads.length, maskSum: sum(mask),
    groups: [...gs.keys()].map((k: number) => ({ k, slabs: stat(gs.get(k)!.slabs), edges: stat(gs.get(k)!.edges) })),
    filled: sum(filled),
    at: [[10, 10], [100, 40], [120, 70], [50, 100]].map(([x, z]) => levels.at(x, z)),
    groundUnder: [[10, 10], [100, 40]].map(([x, z]) => levels.groundUnder(x, z)),
    roadKey: Ok.roadKey(world), townKey: Ok.townKey(world), looksKey: Ok.looksKey(world),
  };
}

// The town's paving: the real town (flats, bays, a car park) and a slanted court, its layers by chunk.
{
  const t = realTown();
  const cut = { plots: t.plots, meta: t.meta, parking: t.parking, carParks: t.carParks, width: t.width, depth: t.depth, storeyDepth: t.storeyDepth };
  const world: any = { ...cut };
  const p = Tp.townPaving(world);
  const [w, d] = [t.width, t.storeyDepth ?? t.depth];
  const layers = Sg.pavingLayers(world, null);
  const ids = Sg.streetGroundChunks(world);
  const adds = ids.map((id: number) => { const plan: any = { batches: new Map(), ground: [] }; Sg.streetGround(plan, world, id); return { id, key: Sg.streetGroundKey(world, id, 0, true), sk: Sg.streetGroundKey(world, id, -1, false), signs: [...plan.batches.values()], ground: plan.ground.map((g: any) => ({ name: g.name, geo: stat(g.geo) })) }; });
  out.paving = {
    world: cut,
    pieces: p.pieces.map((q: any) => ({ kind: q.kind, edge: q.edge, surface: q.surface, n: q.poly.length, holes: q.holes.length, cuts: q.cuts?.length ?? 0 })),
    bays: p.bays, signs: p.signs, tiles: sum(p.tiles(w, d)), mask: sum(p.mask(w, d)), maskAny: sum(p.mask(w, d, true)),
    parts: [...p.parts(w, d)].map(([k, v]: any) => [k, v]).sort((a: any, b: any) => a[0] - b[0]),
    layers: layers.map((g: any) => ({ name: g.name, geo: stat(g.geo) })),
    ids, adds,
  };
  const rects = [{ x: 4, z: 2, w: 1, d: 6 }, { x: 10, z: 4, w: 3, d: 8, look: 'concrete' }, { x: 12, z: 8, w: 1, d: 6, look: 'brick' }, { x: 20, z: 3, w: 4, d: 2.2 }, { x: 2.5, z: 12, w: 2, d: 3, look: 'nonsense' }];
  const g1 = new Geo(); Pv.pavedRects(g1, rects, rects, 0.014);
  const g2 = new Geo(); Pv.pavedRects(g2, rects, rects, 0.014, { pad: (x: number) => (x < 15 ? 0.7 : null), terrain: (x: number, z: number) => 0.1 * x + 0.05 * z });
  out.pavedRects = { flat: stat(g1), ground: stat(g2), layers: Pv.pathLayers(rects, 'town').map(([n, r, m, y]: any) => [n, r, m, y]), unpaved: Pv.unpaved(rects) };
  out.carriageway = [1, 2, 2.6, 3.65, 5, 7].map((h) => { const c = Pv.carriageway(h); return { at: c.at, tone: [-h, -h / 2, 0, 0.3, h / 3, h].map((o) => c.tone(o)) }; });
  out.vary = [[0, 0], [3.3, 7.1], [100.5, -20.2]].map(([x, z]) => Pv.asphaltVary(x, z));
  out.repair = Pv.repair(3, 4);
  out.tint = [[0.5, undefined], [0.8, [0.9, 1, 0.78]], [2, undefined], [-1, undefined]].map(([l, c]: any) => Pv.tint(l, c));
  out.clip = { by: Tp.clipBy([[0, 0], [4, 0], [4, 4], [0, 4]], [1, 0], [1, 4]), rect: Tp.clipRect([[0, 0], [4, 1], [3, 5]], 1, 1, 3, 3), terrain: Tp.terrainPieces([[1, 1], [5, 1.5], [4.5, 5], [1.5, 4]]), cells: Tp.courseCells(0, 0, 12, 6, 5) };
}

// Country roads: the tests' lands.
{
  const near = (x: number, z: number) => Math.hypot(Math.max(-x, 0, x - 400), Math.max(-z, 0, z - 400));
  const mk = (land: any, roads: any[], w = 400, d = 400) => new Cr.CountryRoads(land, { width: w, depth: d, meta: { roads } } as any, 'Test');
  const wet = (_x: number, z: number) => Math.min(z - 190, 210 - z);
  const outr = (z: number) => ({ points: [[40, z], [0, z]], width: 7, ends: ['join', 'out'], kind: 'country' });
  const dump = (c: any) => ({ roads: c.roads.map((r: number[][]) => sum(r.flat())), lens: c.roads.map((r: any) => r.length), motorways: [...c.motorways], barriers: c.barriers.map((b: number[][]) => sum(b.flat())), pairs: [...c.pairs], decks: [...c.decks].map(([k, v]: any) => [k, v.on.filter(Boolean).length, sum(v.bed)]), links: c.links });
  const a = mk({ seed: 11, w: 400, d: 400, ring: 260, ground: (_x: number, z: number) => Math.abs(z - 200) * 0.4, waterEdge: wet, distanceToTown: near }, [outr(150), outr(260)]);
  const mid = (x: number) => 200 - 80 * Math.min(1, Math.max(0, -x / 80));
  const b = [1, 2, 3, 4, 5, 6, 7, 8].map((seed) => mk({ seed, w: 400, d: 400, ring: 260, ground: (x: number, z: number) => Math.abs(z - mid(x)) * 0.4, waterEdge: (x: number, z: number) => 10 - Math.abs(z - mid(x)), distanceToTown: near }, [{ points: [[40, 150], [0, 150]], width: 7, ends: ['join', 'out'], kind: 'country' }]));
  const outside = (x: number, z: number) => Math.max(0, -x, x - 200, -z, z - 200);
  const mline = (z: number, oneway: number) => ({ points: Array.from({ length: 21 }, (_, i) => [i * 10, z]), width: 11, ends: ['out', 'out'], kind: 'motorway', oneway });
  const mland = (bridge: number | null) => ({ seed: 1, w: 200, d: 200, ring: 300, ground: (x: number) => (x < 1 ? -3 : 0.5), waterEdge: (x: number) => (x < 1 ? 1 - x : -100), distanceToTown: outside, follows: true, water: -0.35, ...(bridge === null ? {} : { surface: () => bridge }) });
  const c = mk(mland(4), [mline(100, 1), mline(109, -1)], 200, 200);
  const e = mk(mland(null), [mline(100, 1), mline(109, -1)], 200, 200);
  const old = new Cr.CountryRoads({ seed: 5, w: 100, d: 100, ring: 260, ground: () => 0, waterEdge: () => -100, distanceToTown: () => 0 } as any, { width: 100, depth: 100, meta: { streets: [{ x: 0, z: 10, w: 100, d: 7 }, { x: 0, z: 40, w: 100, d: 7 }, { x: 0, z: 70, w: 100, d: 7 }] } } as any, 'Old');
  const probes = [[-100, 104.5], [260, 100], [10, 100], [-50, 109], [-200, 90]];
  out.country = { a: dump(a), b: b.map(dump), c: { ...dump(c), near: probes.map(([x, z]) => c.near(x, z)) }, e: dump(e), old: { ...dump(old), link: [old.onLink(-3, 20, 0), old.onLink(50, 50, 0)] } };
}
writeFileSync(new URL('./golden.json', import.meta.url).pathname, JSON.stringify(out, rep));
