// Goldens for G-09 (client-game jobs.rs, townJobs.slow), from the TS only:
// `cd web && nice -n 19 bun ../crates/client/game/goldens/g09.ts` writes jobs.json: each town job the test runs,
// run as the worker runs it (`runTownJob` between two structured clones), and what it made: a draft as the FNV-1a 64
// of its canonical JSON (as g07.ts hashes one), the houses' ids and each house's canonical hash, the steps told, a town
// file's hash. `populate` and `randomHousehold` roll from `mulberry32(1)` here (the TS test lets them roll
// Math.random: it compares the worker with the page only).
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const PUBLIC = new URL('../../../../web/public', import.meta.url).pathname;
const OUT = new URL('.', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;

const SRC = '../../../../web/src';
const H = await import(`${SRC}/game/housegen.ts`);
const T = await import(`${SRC}/game/town.ts`);
const { landHash } = await import(`${SRC}/game/land.ts`);
const { Content } = await import(`${SRC}/content/content.ts`);
const { runTownJob } = await import(`${SRC}/game/townJobs.ts`);
const { populate } = await import(`${SRC}/game/people.ts`);
const { randomHousehold } = await import(`${SRC}/game/household.ts`);
const { mulberry32 } = await import(`${SRC}/game/noise.ts`);
const { AssetRegistry } = await import(`${SRC}/assets/registry.ts`);

const content = await Content.load('http://localhost/content/base.json');
T.useTownContent(content);
const assets = await AssetRegistry.load('http://localhost/assets/manifest.json', []);
const json = (file: string) => JSON.parse(readFileSync(`${PUBLIC}/content/${file}`, 'utf8'));
const t = { ...json('houses.json'), gen: json('housegen.json'), info: H.objectInfos(content), lampTiles: content.lampTiles, windowTiles: content.windowTiles };

const canon = (v: unknown): unknown =>
  Array.isArray(v) ? v.map(canon) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().filter((k) => (v as Record<string, unknown>)[k] !== undefined).map((k) => [k, canon((v as Record<string, unknown>)[k])])) : v;
function fnv(s: string): string {
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(s)) h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return h.toString(16).padStart(16, '0');
}
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const plain = (d: any) => JSON.parse(JSON.stringify({ ...d, ...(d.open ? { open: { ...d.open, ...(d.open.land ? { land: landHash(d.open.land) } : {}) } } : {}) }));
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const hash = (d: any) => fnv(JSON.stringify(canon(plain(d))));
const FULL = process.env.FULL;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const inWorker = (job: any, step?: (s: string) => void) => structuredClone(runTownJob(content, t, structuredClone(job), step));

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const out: Record<string, any> = {};
const worlds = [
  { kind: 'country', seed: 7 },
  { kind: 'farm', seed: 3141 },
  { kind: 'seaside', seed: 271828, name: 'Typed In', options: { town: 'town', hills: 'hilly' } },
  { kind: 'forest', seed: 99 },
] as const;
for (const w of worlds) {
  const name = 'name' in w ? w.name : undefined;
  const options = 'options' in w ? w.options : undefined;
  const t0 = performance.now();
  const made = inWorker({ kind: 'world', world: w.kind, seed: w.seed, name, options });
  const ms = Math.round(performance.now() - t0);
  const label = `${w.kind} ${w.seed}`;
  if (FULL) writeFileSync(`${FULL}.${label.replace(/ /g, '_')}.json`, JSON.stringify(canon(plain(made.draft))));
  out[label] = {
    draft: hash(made.draft),
    houses: made.houses.map(([id]: [string]) => id).sort(),
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    built: Object.fromEntries(made.houses.map(([id, h]: [string, any]) => [id, fnv(JSON.stringify(canon(JSON.parse(JSON.stringify(h)))))])),
    plan: made.plan ? hash(made.plan) : null,
    marks: made.marks ?? null,
    ms,
  };
  console.log(label, out[label].draft, ms, 'ms');
}
const steps: string[] = [];
const c909 = inWorker({ kind: 'world', world: 'country', seed: 909 }, (s) => steps.push(s));
out['country 909'] = { steps, draft: hash(c909.draft) };

const roll = mulberry32(1);
const town = populate(content, assets, t, T.generateWorld(content, t, 'country', 4242), undefined, roll);
const player = randomHousehold(content, assets, 2, [], {}, roll);
const slot = T.vacantSlots(town)[0].index;
const job = { kind: 'assemble', town, player, slot, options: { mode: 'living', lifespan: 'normal' }, random: 12345 };
const a = inWorker(job);
const other = inWorker({ ...job, random: 54321 });
out['assemble 4242'] = { town: hash(town), player: fnv(JSON.stringify(canon(JSON.parse(JSON.stringify(player))))), slot, lot: fnv(JSON.stringify(canon(JSON.parse(a.lot)))), other: fnv(JSON.stringify(canon(JSON.parse(other.lot)))) };
if (FULL) writeFileSync(`${FULL}.lot.json`, a.lot);
console.log('assemble', out['assemble 4242']);
writeFileSync(`${OUT}/jobs.json`, `${JSON.stringify(out, null, 1)}\n`);
