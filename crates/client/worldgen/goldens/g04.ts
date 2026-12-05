// Goldens for G-04 (country_router.rs, motorway.rs), from the TS: every call the generator makes to the country
// router and the motorway while it lays real worlds (the slow tests' worlds), with what it was given and what it gave.
// `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g04.ts` writes routes.json here.
//
// The calls are caught by wrapping `CountryRouter`'s methods (the outermost call only) and `motorway.ts`'s exports
// (`mock.module`). Closures are given as data: the motorway's water is its 1 m mask (probed whole, then checked), a
// place's land height and the villages' room as the answers the TS gave, in order; a `route` call's goal and guess as
// every answer they gave that was an end, and every guess (the Rust's guesses are asked of the same cells, or it fails).
import { mock } from 'bun:test';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const OUT = new URL('.', import.meta.url).pathname;
const WEB = new URL('../../../../web/', import.meta.url).pathname;
const PUBLIC = `${WEB}public`;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;

type Pt = [number, number];
type Any = any; // eslint-disable-line @typescript-eslint/no-explicit-any

/** A 0/1 mask as the lengths of its runs, the first of 0s. */
const rle = (m: ArrayLike<number>) => {
  const out: number[] = [];
  let [v, n] = [0, 0];
  for (let i = 0; i < m.length; i++) {
    const x = m[i] ? 1 : 0;
    if (x === v) n++;
    else {
      out.push(n);
      [v, n] = [x, 1];
    }
  }
  out.push(n);
  return out;
};

// ---- the tables: each cells, road and mask once ----
let cellsIds = new Map<object, number>();
let cellsOut: Any[] = [];
let roadIds = new Map<string, number>();
let roadOut: string[] = [];
let maskOut: number[][] = [];
let maskIds = new Map<string, number>();
const cellsId = (c: Any) => {
  let id = cellsIds.get(c);
  if (id === undefined) {
    cellsIds.set(c, (id = cellsOut.length));
    cellsOut.push({ w: c.W, d: c.D, height: Array.from(c.height), water: rle(c.water), woods: rle(c.woods) });
  }
  return id;
};
/** A road as it is when the call is made (roads change in place: each version once). */
const roadId = (r: object) => {
  const key = JSON.stringify(r);
  let id = roadIds.get(key);
  if (id === undefined) {
    roadIds.set(key, (id = roadOut.length));
    roadOut.push(key);
  }
  return id;
};
const maskId = (m: number[]) => {
  const key = m.join(',');
  let id = maskIds.get(key);
  if (id === undefined) {
    maskIds.set(key, (id = maskOut.length));
    maskOut.push(m);
  }
  return id;
};
const roadsOf = (roads: readonly object[]) => roads.map(roadId);
const rectOf = (r: Any) => ({ x: r.x, z: r.z, w: r.w, d: r.d });
const portOf = (q: Any) => q && { road: q.road, end: q.end, area: q.area, p: q.p, dir: q.dir, used: q.used };
/** A way, and that its point is its port's own just when the two are equal (the Rust tells them so). */
const wayOf = (w: Any) => {
  if (!w) return null;
  if (w.port && (w.p === w.port.p) !== (w.p[0] === w.port.p[0] && w.p[1] === w.port.p[1])) throw new Error('a way at its port by value, not by identity');
  return { p: w.p, dir: w.dir, ...(w.reach !== undefined ? { reach: w.reach } : {}), ...(w.port ? { port: portOf(w.port) } : {}) };
};

// ---- the motorway's calls ----
let motorway: Any[] = [];
/** The motorway's water (`macro.ts` `motorWet`: a 1 m mask over W × D), probed whole and checked between. */
function wetMask(wet: (x: number, z: number) => boolean, W: number, D: number): number {
  const m = new Uint8Array(W * D);
  for (let z = 0; z < D; z++) for (let x = 0; x < W; x++) m[z * W + x] = wet(x + 0.5, z + 0.5) ? 1 : 0;
  for (let k = 0; k < 4000; k++) {
    const [x, z] = [((k * 7.31) % (W + 20)) - 10, ((k * 3.77) % (D + 20)) - 10];
    const want = x >= 0 && z >= 0 && x < W && z < D && m[Math.floor(z) * W + Math.floor(x)] === 1;
    if (wet(x, z) !== want) throw new Error('the motorway water is not a 1 m mask');
  }
  return maskId(rle(m));
}
const routeOf = (r: Any) => ({ middle: r.middle, ways: r.ways, blocked: rle(r.blocked), gates: r.gates, name: r.name, junction: r.junction, heights: r.heights.map((v: number) => (Number.isNaN(v) ? 'NaN' : v)) });
/** A site as data, its closures' answers caught as they are given (`log`). */
function siteOf(s: Any) {
  const out: Any = { cells: cellsId(s.land), areas: s.areas.map((a: Any) => ({ rect: rectOf(a.rect), centre: a.centre })), roads: roadsOf(s.roads), seed: s.seed, wet: wetMask(s.wet, s.land.W, s.land.D) };
  if (s.skip !== undefined) out.skip = s.skip;
  const site = { ...s };
  if (s.height) {
    out.height = [] as [string, number][];
    site.height = (x: number, z: number) => {
      const v = s.height(x, z);
      out.height.push([`${x},${z}`, v]);
      return v;
    };
  }
  if (s.room) {
    out.room = [] as number[];
    site.room = (clear: Any) => {
      const v = s.room(clear);
      out.room.push(v);
      return v;
    };
  }
  return { out, site };
}
mock.module(`${WEB}src/game/motorway.ts`, async () => {
  const real = await import(`${WEB}src/game/motorway.ts?real`);
  return {
    ...real,
    routeMotorway: (s: Any) => {
      lastWorld = [s.land.W, s.land.D];
      const { out, site } = siteOf(s);
      const t0 = performance.now();
      const made = real.routeMotorway(site);
      took.motorway += performance.now() - t0;
      motorway.push({ m: 'route', site: out, out: 'failed' in made ? { failed: made.failed } : routeOf(made) });
      return made;
    },
    withVillages: (route: Any, s: Any) => {
      const { out, site } = siteOf(s);
      const t0 = performance.now();
      const made = real.withVillages(route, site);
      took.motorway += performance.now() - t0;
      motorway.push({ m: 'villages', route: routeOf(route), site: out, out: routeOf(made) });
      return made;
    },
    finishMotorway: (route: Any, roads: Any[], wet: Any, town: Pt, base: number, name: (n: string) => string) => {
      const names: string[] = [];
      // (The land's heights its course was judged on, as `clearsUnder` asks them.)
      const height: [string, number][] = [];
      const judged = route.height
        ? {
            ...route,
            height: (x: number, z: number) => {
              const v = route.height(x, z);
              height.push([`${x},${z}`, v]);
              return v;
            },
          }
        : route;
      const t0 = performance.now();
      const made = real.finishMotorway(judged, roads, wet, town, base, (n: string) => {
        const v = name(n);
        names.push(n, v);
        return v;
      });
      took.motorway += performance.now() - t0;
      motorway.push({
        m: 'finish',
        route: routeOf(route),
        roads: roadsOf(roads),
        wet: wetMaskSized(wet),
        town,
        base,
        names,
        ...(route.height ? { height } : {}),
        out: made && { roads: made.roads, under: [...made.under.entries()], junction: made.junction, crossings: made.crossings },
      });
      return made;
    },
  };
});
/** `finishMotorway`'s water: the world's size is the motorway's cells' (the last `routeMotorway` site's). */
let lastWorld: [number, number] = [0, 0];
const wetMaskSized = (wet: Any) => wetMask(wet, lastWorld[0], lastWorld[1]);

// ---- the router's calls ----
const CR = await import(`${WEB}src/game/countryRouter.ts`);
const routers = new Map<object, Any>();
let routerOut: Any[] = [];
let depth = 0;
/** How long the outermost calls took (ms), the router's and the motorway's. */
let took = { router: 0, motorway: 0 };
const routerOf = (r: Any) => {
  let got = routers.get(r);
  if (!got) {
    got = { cells: cellsId(r.cells), areas: r.areas.map((a: Any) => rectOf(a.rect)), spec: { classic: !!r.spec.classic, ...(r.spec.climb !== undefined ? { climb: r.spec.climb } : {}) }, blocked: rle(r.blocked), calls: [] };
    routers.set(r, got);
    routerOut.push(got);
  }
  return got;
};
const proto = CR.CountryRouter.prototype as Any;
const costsOf = new WeakMap<object, Pt[]>();
const realCosts = proto.costs;
proto.costs = function (ends: Pt[]) {
  const c = realCosts.call(this, ends);
  costsOf.set(c, ends);
  return c;
};
/** `name`'s calls (the outermost) caught: `args` and `out` as data. */
function wrap(name: string, args: (...a: Any[]) => Any, out: (v: Any, self: Any, a: Any[]) => Any) {
  const real = proto[name];
  proto[name] = function (this: Any, ...a: Any[]) {
    if (depth > 0) return real.apply(this, a);
    const rec = routerOf(this);
    const roads = roadsOf(this.roads);
    const given = args.apply(this, a);
    depth++;
    let v: Any;
    const t0 = performance.now();
    try {
      v = real.apply(this, a);
    } finally {
      depth--;
      took.router += performance.now() - t0;
    }
    rec.calls.push({ m: name, roads, ...given.data, out: out(v, this, a) });
    return v;
  };
}
const roadPlan = (r: Any) => r;
const laidOf = (v: Any) => ({ laid: v.laid, first: v.first, last: v.last });
wrap('road', (a, cells, b, ends, name) => ({ data: { a: wayOf(a), cells, b: wayOf(b), ends, name } }), roadPlan);
wrap('toEdge', (a, cells, side, name) => ({ data: { a: wayOf(a), cells, side, name } }), roadPlan);
wrap('course', (whole, a, cells, b, side) => ({ data: { whole, a: wayOf(a), cells: cells ?? null, b: wayOf(b), side: side ?? -1 } }), laidOf);
wrap('settle', (road) => ({ data: { road } }), roadPlan);
wrap('fault', (road) => ({ data: { road } }), (v) => v);
wrap('tooSteep', (pts) => ({ data: { pts } }), (v) => v);
wrap('via', (q, toward) => ({ data: { q: portOf(q), toward } }), wayOf);
wrap('onward', (q, others) => ({ data: { q: portOf(q), others: others.map(portOf) } }), (v, self, a) => ({
  made: v && { road: v.made.road, to: portOf(v.made.to) ?? null, bad: v.made.bad, cells: v.made.cells, b: wayOf(v.made.b), side: v.made.side },
  from: v && wayOf(v.from),
  steep: self.steepOn.has(a[0]),
}));
wrap('layOnward', (on) => ({ data: { on: { made: { road: on.made.road, to: portOf(on.made.to) ?? null, bad: on.made.bad, cells: on.made.cells, b: wayOf(on.made.b), side: on.made.side }, from: wayOf(on.from) } } }), laidOf);
// (`route`: its goal's and guess's answers caught; its costs are `costs(ends)`'s.)
{
  const real = proto.route;
  proto.route = function (this: Any, from: Any[], goal: Any, h: Any, toward: Any, costs: Any) {
    if (depth > 0) return real.call(this, from, goal, h, toward, costs);
    const rec = routerOf(this);
    const ends = costs ? costsOf.get(costs) : [];
    if (!ends) throw new Error('a route over costs not from `costs`');
    const goals = new Map<string, number>();
    const guesses = new Map<number, number>();
    const g = (i: number, hd?: number, loose?: boolean) => {
      const v = goal(i, hd, loose);
      goals.set(`${i},${hd ?? -1},${loose ? 1 : 0}`, v);
      return v;
    };
    const hh = (i: number) => {
      const v = h(i);
      guesses.set(i, v);
      return v;
    };
    const roads = roadsOf(this.roads);
    depth++;
    let v: Any;
    const t0 = performance.now();
    try {
      v = real.call(this, from, g, hh, toward, costs);
    } finally {
      depth--;
      took.router += performance.now() - t0;
    }
    // (The goal's answers that were ends, flat: cell, heading (-1 none), loose, cost; the rest were -1. The guesses flat: cell, guess.)
    const ends0 = [...goals].filter(([, v]) => v >= 0).flatMap(([k, v]) => [...k.split(',').map(Number), v]);
    rec.calls.push({ m: 'route', roads, from: from.map(wayOf), toward: toward ?? null, ends, goals: ends0, guesses: [...guesses].flat(), out: v && { cells: v.cells, from: v.from, h: v.h ?? null, steered: v.steered } });
    return v;
  };
}

// ---- the worlds ----
const { Content } = await import(`${WEB}src/content/content.ts`);
const { objectInfos } = await import(`${WEB}src/game/housegen.ts`);
const { useTownContent } = await import(`${WEB}src/game/town.ts`);
const { generateFromSpec, landDraft, layOn } = await import(`${WEB}src/game/macro.ts`);
const { CLASSIC } = await import(`${WEB}src/game/world.ts`);
const content = await Content.load('http://localhost/content/base.json');
useTownContent(content);
const json = (file: string) => JSON.parse(readFileSync(`${PUBLIC}/content/${file}`, 'utf8'));
const t = { ...json('houses.json'), gen: json('housegen.json'), info: objectInfos(content), lampTiles: content.lampTiles, windowTiles: content.windowTiles };

const worlds: [string, () => Any][] = [
  // countryCorridors' Oakview and countryBends' Elder Green; motorwayFit's classic seed 11; a place's (country, medium).
  ['classic medium 104735', () => generateFromSpec(content, t, CLASSIC.medium, 104735)],
  ['classic small 199762', () => generateFromSpec(content, t, CLASSIC.small, 199762)],
  ['country medium 104736', () => layOn(content, t, landDraft(content, t, 'country', { size: 'medium' }, 104729 + 7), {}, { waterKept: true })],
  ['mountain small 104737', () => layOn(content, t, landDraft(content, t, 'mountain', { size: 'small' }, 104729 + 8), {}, { waterKept: true })],
];
const out: Any[] = [];
for (const [name, make] of worlds) {
  [cellsIds, cellsOut, roadIds, roadOut, maskOut, maskIds, motorway, routerOut] = [new Map(), [], new Map(), [], [], new Map(), [], []];
  routers.clear();
  took = { router: 0, motorway: 0 };
  const t0 = performance.now();
  const d = make();
  const ms = performance.now() - t0;
  out.push({ name, town: d.name, cells: cellsOut, roads: roadOut.map((s) => JSON.parse(s)), masks: maskOut, motorway, routers: routerOut });
  console.log(name, d.name, Math.round(ms), 'ms', 'router', took.router.toFixed(1), 'motorway', took.motorway.toFixed(1), routerOut.map((r) => r.calls.length), motorway.map((m) => m.m));
}
const replacer = (_k: string, v: unknown) => (typeof v === 'number' && !Number.isFinite(v) ? String(v) : v);
writeFileSync(`${OUT}routes.json`, JSON.stringify(out, replacer));
